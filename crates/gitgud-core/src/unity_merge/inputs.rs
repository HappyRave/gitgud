use std::sync::Arc;

use serde::Serialize;

use super::{
    CachedMergeStages, MergedFile, PropertyMerge, RowPick, analyze_parsed, counts_parsed,
    merge_parsed, parse,
};
use crate::diff::is_binary;
use crate::lfs::{lfs_is_hydrated, lfs_object_path, parse_lfs_pointer};
use crate::repo::{Error, Repo, read_err};
use crate::unity_yaml::{is_unity_yaml_path, repo_guid_index};

const MERGED_CACHE_CAP: usize = 4;

/// An LFS object a property merge needs that isn't downloaded yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingObject {
    /// `base`, `yours` or `theirs`.
    pub side: String,
    pub oid: String,
    pub size: u64,
}

/// Whether a conflicted file can be merged by property, and what that would do (R9's offer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MergeOffer {
    Ready {
        yours: usize,
        theirs: usize,
        clashes: usize,
        objects: usize,
    },
    NeedsFetch {
        missing: Vec<MissingObject>,
    },
    Unavailable {
        reason: String,
    },
}

enum ReadStages {
    Ready(Arc<CachedMergeStages>),
    NeedsFetch(Vec<MissingObject>),
    Unavailable(String),
}

/// The three parsed versions of conflicted `path` as cached stages, LFS objects read from the local store.
fn cached_stages(repo: &Repo, path: &str) -> Result<ReadStages, Error> {
    if !is_unity_yaml_path(path) {
        return Ok(ReadStages::Unavailable(format!(
            "{path} isn't a Unity YAML file"
        )));
    }
    let stage_oids = repo.stage_oids(path)?;
    {
        let mut cache = repo
            .merge_stages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(pos) = cache
            .iter()
            .position(|c| c.path == path && c.stage_oids == stage_oids)
        {
            let entry = cache.remove(pos);
            let cached = Arc::new(CachedMergeStages {
                path: entry.path.clone(),
                stage_oids: entry.stage_oids,
                lfs: entry.lfs,
                parsed: entry.parsed.clone(),
                base: entry.base.clone(),
                ours: entry.ours.clone(),
                theirs: entry.theirs.clone(),
            });
            cache.push(entry);
            return Ok(ReadStages::Ready(cached));
        }
    }
    let [base_oid, ours_oid, theirs_oid] = stage_oids;
    let (Some(ours_oid), Some(theirs_oid)) = (ours_oid, theirs_oid) else {
        return Ok(ReadStages::Unavailable("one side deleted the file".into()));
    };
    let gix = repo.gix();
    let read_blob = |oid: Option<gix::ObjectId>| -> Result<Vec<u8>, Error> {
        match oid {
            Some(id) => Ok(gix.find_blob(id).map_err(read_err)?.data.clone()),
            None => Ok(Vec::new()),
        }
    };
    let mut missing = Vec::new();
    let mut texts = Vec::new();
    let mut lfs = false;
    for (side, oid) in [
        ("base", base_oid),
        ("yours", Some(ours_oid)),
        ("theirs", Some(theirs_oid)),
    ] {
        let bytes = read_blob(oid)?;
        let bytes = match parse_lfs_pointer(&bytes) {
            Some((oid, size)) if !lfs_is_hydrated(repo, &oid) => {
                if side != "base" {
                    lfs = true;
                }
                missing.push(MissingObject {
                    side: side.into(),
                    oid,
                    size,
                });
                continue;
            }
            Some((oid, _)) => {
                if side != "base" {
                    lfs = true;
                }
                std::fs::read(lfs_object_path(repo, &oid)).map_err(read_err)?
            }
            None => bytes,
        };
        let name = match side {
            "base" => "the common version",
            other => other,
        };
        if is_binary(&bytes) {
            return Ok(ReadStages::Unavailable(format!(
                "{name} is saved as binary (Asset Serialization isn't Force Text)"
            )));
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return Ok(ReadStages::Unavailable(format!("{name} isn't UTF-8 text")));
        };
        if !text.is_empty() && !text.contains("--- !u!") {
            return Ok(ReadStages::Unavailable(format!(
                "{name} has no Unity objects"
            )));
        }
        texts.push(text);
    }
    if !missing.is_empty() {
        return Ok(ReadStages::NeedsFetch(missing));
    }
    let theirs = texts.pop().unwrap_or_default();
    let ours = texts.pop().unwrap_or_default();
    let base = texts.pop().unwrap_or_default();
    let parsed = match parse(path, &base, &ours, &theirs) {
        Ok(parsed) => Arc::new(parsed),
        Err(Error::Refused(reason)) => return Ok(ReadStages::Unavailable(reason)),
        Err(e) => return Err(e),
    };
    let cached = CachedMergeStages {
        path: path.to_owned(),
        stage_oids,
        lfs,
        parsed,
        base,
        ours,
        theirs,
    };
    let result = Arc::new(CachedMergeStages {
        path: cached.path.clone(),
        stage_oids: cached.stage_oids,
        lfs: cached.lfs,
        parsed: cached.parsed.clone(),
        base: cached.base.clone(),
        ours: cached.ours.clone(),
        theirs: cached.theirs.clone(),
    });
    let mut cache = repo
        .merge_stages
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.retain(|c| !(c.path == path && c.stage_oids == stage_oids));
    if cache.len() >= MERGED_CACHE_CAP {
        cache.remove(0);
    }
    cache.push(cached);
    Ok(ReadStages::Ready(result))
}

fn ready(repo: &Repo, path: &str) -> Result<Arc<CachedMergeStages>, Error> {
    match cached_stages(repo, path)? {
        ReadStages::Ready(v) => Ok(v),
        ReadStages::NeedsFetch(_) => Err(Error::Refused(format!(
            "{path}: download its LFS versions first"
        ))),
        ReadStages::Unavailable(reason) => Err(Error::Refused(format!("{path}: {reason}"))),
    }
}

/// What merging conflicted `path` by property would do, or why it can't.
///
/// # Errors
/// [`Error::Read`] when the index or an LFS object can't be read.
pub fn offer(repo: &Repo, path: &str) -> Result<MergeOffer, Error> {
    let v = match cached_stages(repo, path)? {
        ReadStages::Ready(v) => v,
        ReadStages::NeedsFetch(missing) => return Ok(MergeOffer::NeedsFetch { missing }),
        ReadStages::Unavailable(reason) => return Ok(MergeOffer::Unavailable { reason }),
    };
    let (yours, theirs, clashes, objects) = counts_parsed(&v.parsed);
    Ok(MergeOffer::Ready {
        yours,
        theirs,
        clashes,
        objects,
    })
}

/// Every change in conflicted `path` (R9's table).
///
/// # Errors
/// [`Error::Refused`] when it can't be merged by property.
pub fn conflict_merge(repo: &Repo, path: &str) -> Result<PropertyMerge, Error> {
    let v = ready(repo, path)?;
    Ok(analyze_parsed(
        path,
        &v.parsed,
        &v.base,
        &v.ours,
        &v.theirs,
        &repo_guid_index(repo),
    ))
}

/// Conflicted `path` merged with `picks`, and whether it's stored in LFS (then the text
/// is what the work tree holds, not what git stores).
///
/// # Errors
/// [`Error::Refused`] when it can't be merged by property or a pick is stale.
pub fn conflict_merged(
    repo: &Repo,
    path: &str,
    picks: &[RowPick],
) -> Result<(MergedFile, bool), Error> {
    let v = ready(repo, path)?;
    let merged = merge_parsed(path, &v.parsed, picks, &repo_guid_index(repo))?;
    Ok((merged, v.lfs))
}
