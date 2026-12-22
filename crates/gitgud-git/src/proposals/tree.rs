use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use gix::ObjectId;

use super::{CreateProposalInput, assign_hunk_ids, has_proposal_side};
use crate::cli::GitCli;
use crate::diff::is_binary;
use crate::paths::work_tree_path;
use crate::repo::{EntryKind, Error, Repo, Scratch, Status, read_err};
use crate::unity_meta::expand_meta_pairs;
use crate::unity_scan::find_unity_root;
use crate::worktree::Side;

pub(crate) struct PreparedTree {
    pub(crate) tree_oid: String,
    pub(super) base_id: String,
    pub(super) head_oid: Option<ObjectId>,
    pub(crate) head_tree_id: Option<ObjectId>,
    pub(super) selected_paths: Vec<String>,
}

struct MatchedSidePatches<'a> {
    entry: &'a crate::repo::Entry,
    staged: Vec<Vec<u8>>,
    unstaged: Vec<Vec<u8>>,
}

fn staged_entry_state(
    git: &GitCli,
    root: &Path,
    idx_env: &[(&str, &Path)],
    gix_repo: &gix::Repository,
    path: &str,
) -> Result<Option<(String, String, Vec<u8>)>, Error> {
    let out = if idx_env.is_empty() {
        git.run(
            root,
            &[
                "--literal-pathspecs",
                "ls-files",
                "--stage",
                "-z",
                "--",
                path,
            ],
            None,
        )?
    } else {
        git.run_env(
            root,
            &[
                "--literal-pathspecs",
                "ls-files",
                "--stage",
                "-z",
                "--",
                path,
            ],
            None,
            idx_env,
        )?
    };
    let Some(rec) = out.split('\0').find(|r| !r.is_empty()) else {
        return Ok(None);
    };
    let Some((meta, _)) = rec.split_once('\t') else {
        return Err(Error::Read(format!("unexpected ls-files record: {rec:?}")));
    };
    let mut parts = meta.split_whitespace();
    let (Some(mode), Some(oid_hex)) = (parts.next(), parts.next()) else {
        return Err(Error::Read(format!("unexpected ls-files meta: {meta:?}")));
    };
    let oid = ObjectId::from_hex(oid_hex.as_bytes()).map_err(read_err)?;
    let mut blob = gix_repo.find_blob(oid).map_err(read_err)?;
    Ok(Some((
        mode.to_owned(),
        oid_hex.to_owned(),
        blob.take_data(),
    )))
}

pub(super) fn merge_three_way_bytes(
    git: &GitCli,
    repo: &Repo,
    ours: &[u8],
    base: &[u8],
    theirs: &[u8],
    conflict_msg: &str,
) -> Result<Vec<u8>, Error> {
    if is_binary(ours) || is_binary(base) || is_binary(theirs) {
        return Err(Error::Refused(conflict_msg.to_owned()));
    }
    let scratch = Scratch::new(repo, "proposal-merge")?;
    let o = scratch.write("ours", ours)?;
    let b = scratch.write("base", base)?;
    let t = scratch.write("theirs", theirs)?;
    let (code, out, err) = git.run_status_bytes(
        repo.root(),
        &["merge-file", "-p", "--quiet", &o, &b, &t],
        None,
    )?;
    if code == 0 {
        Ok(out)
    } else if code > 0 && code <= 127 {
        Err(Error::Refused(conflict_msg.to_owned()))
    } else {
        Err(crate::cli::command_error(
            &["merge-file", "-p", "--quiet"],
            err.trim().to_owned(),
        ))
    }
}

fn apply_unstaged_on_partial_index(
    repo: &Repo,
    git: &GitCli,
    gix_repo: &gix::Repository,
    tmp_idx: &Path,
    path: &str,
    unstaged_patches: &[u8],
) -> Result<(), Error> {
    let root = repo.root();
    let tmp_env = [("GIT_INDEX_FILE", tmp_idx)];
    let real_state = staged_entry_state(git, root, &[], gix_repo, path)?;
    let scratch = Scratch::new(repo, "proposal-hunk")?;
    let sub_idx = scratch.path("sub.index");
    let sub_env = [("GIT_INDEX_FILE", sub_idx.as_path())];

    if let Some((mode, oid, _)) = &real_state {
        let cacheinfo = format!("{mode},{oid},{path}");
        git.run_env(
            root,
            &["update-index", "--add", "--cacheinfo", &cacheinfo],
            None,
            &sub_env,
        )?;
    } else {
        git.run_env(root, &["read-tree", "--empty"], None, &sub_env)?;
    }
    git.run_env(
        root,
        &["apply", "--cached", "--whitespace=nowarn", "-"],
        Some(unstaged_patches),
        &sub_env,
    )?;

    let unstaged_state = staged_entry_state(git, root, &sub_env, gix_repo, path)?;
    let tmp_state = staged_entry_state(git, root, &tmp_env, gix_repo, path)?;

    let tmp_bytes = tmp_state.as_ref().map(|(_, _, b)| b.as_slice());
    let real_bytes = real_state.as_ref().map(|(_, _, b)| b.as_slice());
    let final_result: Option<(String, Vec<u8>)> = if tmp_bytes == real_bytes {
        unstaged_state.map(|(m, _, b)| (m, b))
    } else {
        let conflict_msg =
            format!("Selected unstaged hunk conflicts with unselected staged changes in {path}");
        match (
            tmp_state.as_ref(),
            real_state.as_ref(),
            unstaged_state.as_ref(),
        ) {
            (Some((_, _, tb)), Some((_, _, rb)), Some((um, _, ub))) => {
                let merged = merge_three_way_bytes(git, repo, tb, rb, ub, &conflict_msg)?;
                Some((um.clone(), merged))
            }
            (None, Some((_, _, rb)), Some((um, _, ub))) => {
                let merged = merge_three_way_bytes(git, repo, &[], rb, ub, &conflict_msg)?;
                if merged.is_empty() {
                    None
                } else {
                    Some((um.clone(), merged))
                }
            }
            (Some(_), Some(_), None) => return Err(Error::Refused(conflict_msg)),
            _ => {
                return Err(Error::Refused(format!(
                    "Cannot isolate unstaged hunk in {path} independently of staged changes"
                )));
            }
        }
    };

    match final_result {
        Some((mode, bytes)) => {
            let new_oid = git
                .run(root, &["hash-object", "-w", "--stdin"], Some(&bytes))?
                .trim()
                .to_owned();
            let cacheinfo = format!("{mode},{new_oid},{path}");
            git.run_env(
                root,
                &["update-index", "--add", "--cacheinfo", &cacheinfo],
                None,
                &tmp_env,
            )?;
        }
        None => {
            git.run_env(
                root,
                &[
                    "--literal-pathspecs",
                    "update-index",
                    "--force-remove",
                    "--",
                    path,
                ],
                None,
                &tmp_env,
            )?;
        }
    }
    Ok(())
}

pub(crate) fn build_proposal_tree(
    repo: &Repo,
    git: &GitCli,
    status: &Status,
    input: &CreateProposalInput,
    tmp_idx: &Path,
) -> Result<PreparedTree, Error> {
    let _ = fs::remove_file(tmp_idx);
    let root = repo.root();
    let gix_repo = repo.gix();
    let head_oid = gix_repo.head_id().ok().map(gix::Id::detach);
    let base_id = head_oid
        .map(|oid| oid.to_string())
        .unwrap_or_else(|| "unborn".into());
    let head_tree_id = head_oid
        .and_then(|oid| gix_repo.find_commit(oid).ok())
        .and_then(|c| c.tree_id().ok())
        .map(gix::Id::detach);

    let idx_env = [("GIT_INDEX_FILE", tmp_idx)];
    if let Some(oid) = head_oid {
        let hex = oid.to_string();
        git.run_env(root, &["read-tree", &hex], None, &idx_env)?;
    }

    let selected_paths: Vec<String>;
    if !input.hunk_ids.is_empty() {
        let wanted: HashSet<&str> = input.hunk_ids.iter().map(String::as_str).collect();
        let mut by_file: BTreeMap<String, MatchedSidePatches<'_>> = BTreeMap::new();
        let mut matched_ids = HashSet::new();
        for entry in &status.entries {
            if !input.paths.is_empty() && !input.paths.iter().any(|p| p == &entry.path) {
                continue;
            }
            for side in [Side::Staged, Side::Unstaged] {
                if !has_proposal_side(entry, side) || entry.kind == EntryKind::Conflicted {
                    continue;
                }
                let hunks = match repo.side_hunks_with_patches(&entry.path, side) {
                    Ok(hunks) => hunks,
                    // Its hunks, if any are wanted, are refused by id below.
                    Err(e) => {
                        eprintln!("gitgud: no hunks proposed from {}: {e}", entry.path);
                        continue;
                    }
                };
                let ids = assign_hunk_ids(&entry.path, side, hunks.iter().map(|(h, _)| h));
                for ((_, raw_patch), hid) in hunks.into_iter().zip(ids) {
                    if wanted.contains(hid.as_str()) {
                        let bucket = by_file.entry(entry.path.clone()).or_insert_with(|| {
                            MatchedSidePatches {
                                entry,
                                staged: Vec::new(),
                                unstaged: Vec::new(),
                            }
                        });
                        match side {
                            Side::Staged => bucket.staged.push(raw_patch),
                            Side::Unstaged => bucket.unstaged.push(raw_patch),
                        }
                        matched_ids.insert(hid);
                    }
                }
            }
        }
        let mut seen_missing = HashSet::new();
        let missing: Vec<&str> = input
            .hunk_ids
            .iter()
            .map(String::as_str)
            .filter(|id| !matched_ids.contains(*id) && seen_missing.insert(*id))
            .collect();
        if !missing.is_empty() {
            return Err(Error::Refused(format!(
                "Unknown or stale hunk ID(s): {}. Refresh status before proposing.",
                missing.join(", ")
            )));
        }
        if by_file.is_empty() {
            return Err(Error::Refused(
                "None of the requested hunk IDs matched current changes".into(),
            ));
        }

        let mut direct_bundle = Vec::new();
        let mut deferred_partial: Vec<(&str, Vec<u8>)> = Vec::new();
        for (path, patches) in &by_file {
            for p in &patches.staged {
                direct_bundle.extend_from_slice(p);
            }
            if !patches.unstaged.is_empty() {
                if patches.entry.index.is_none() {
                    for p in &patches.unstaged {
                        direct_bundle.extend_from_slice(p);
                    }
                } else {
                    let mut combined = Vec::new();
                    for p in &patches.unstaged {
                        combined.extend_from_slice(p);
                    }
                    deferred_partial.push((path.as_str(), combined));
                }
            }
        }

        if !direct_bundle.is_empty() {
            git.run_env(
                root,
                &["apply", "--cached", "--whitespace=nowarn", "-"],
                Some(&direct_bundle),
                &idx_env,
            )?;
        }
        for (path, unstaged_bundle) in deferred_partial {
            apply_unstaged_on_partial_index(repo, git, &gix_repo, tmp_idx, path, &unstaged_bundle)?;
        }
        selected_paths = by_file.into_keys().collect();
    } else {
        let raw_paths: Vec<String> = if input.paths.is_empty() {
            status.entries.iter().map(|e| e.path.clone()).collect()
        } else {
            for p in &input.paths {
                work_tree_path(root, p)?;
            }
            input.paths.clone()
        };
        if raw_paths.is_empty() {
            return Err(Error::Refused(
                "Working copy has no changes to propose".into(),
            ));
        }
        let is_unity = find_unity_root(root).is_some();
        let (expanded, _) = if is_unity {
            expand_meta_pairs(status, &raw_paths)
        } else {
            (raw_paths, Vec::new())
        };
        selected_paths = expanded;
        let pathspec = nul_pathspec(&selected_paths);
        git.run_env(
            root,
            &[
                "--literal-pathspecs",
                "add",
                "-A",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            Some(&pathspec),
            &idx_env,
        )?;
    }

    let tree_oid = git
        .run_env(root, &["write-tree"], None, &idx_env)?
        .trim()
        .to_owned();
    Ok(PreparedTree {
        tree_oid,
        base_id,
        head_oid,
        head_tree_id,
        selected_paths,
    })
}

fn nul_pathspec(paths: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for p in paths {
        out.extend_from_slice(p.as_bytes());
        out.push(0);
    }
    out
}
