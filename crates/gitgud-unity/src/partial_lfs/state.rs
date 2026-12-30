use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::paths::{is_repo_path, read_present};
use crate::repo::{Error, Repo, read_err};

pub(super) const STATE_FILE: &str = "gitgud/lfs-partial.json";

/// What a partial repo keeps downloaded (R10-B, R17, R18), saved in `.git/gitgud/lfs-partial.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct PartialState {
    /// Follow the scenes enabled in Build Settings.
    pub build_scenes: bool,
    /// More scenes or prefabs to keep working on, repo paths.
    pub scenes: Vec<String>,
    /// Packs, folders and files downloaded whole, kept until removed.
    pub kept: Vec<String>,
    /// Scenes switched off: build scenes, added ones, edited ones.
    pub off: Vec<String>,
    /// Packs set to Lean: their models' meshes come down only when a scene uses them.
    pub lean: Vec<String>,
    /// Packs the user has seen in the dialog; one that isn't here is new.
    pub seen: Vec<String>,
}

impl PartialState {
    /// The default for a repo made partial: the build's scenes.
    #[must_use]
    pub fn build() -> Self {
        Self {
            build_scenes: true,
            ..Self::default()
        }
    }

    /// Adds `scene`, switched on.
    pub fn follow(&mut self, scene: &str) {
        self.off.retain(|s| s != scene);
        if !self.scenes.iter().any(|s| s == scene) {
            self.scenes.push(scene.to_owned());
        }
    }
}

/// The saved state of repo `repo`, when it is partial.
///
/// # Errors
/// [`Error::Read`] when the state file can't be read or parsed.
pub fn load_state(repo: &Repo) -> Result<Option<PartialState>, Error> {
    let file = repo.git_dir().join(STATE_FILE);
    let Some(bytes) = read_present(&file)? else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| Error::Read(format!("{}: {e}", file.display())))
}

/// Saves `state` without downloading anything.
///
/// # Errors
/// [`Error::Read`] when the file can't be written.
pub fn save(repo: &Repo, state: &PartialState) -> Result<(), Error> {
    let clean = sanitize_state(state)?;
    save_state(repo, Some(&clean))
}

/// Records newly seen packs on disk when a partial state exists, without re-planning.
/// Returns `true` when `state.seen` actually changed.
pub fn save_seen(repo: &Repo, seen: &[String]) -> Result<bool, Error> {
    let Some(mut state) = load_state(repo)? else {
        return Ok(false);
    };
    let mut changed = false;
    for pack in seen {
        if !state.seen.contains(pack) {
            state.seen.push(pack.clone());
            changed = true;
        }
    }
    if changed {
        save_state(repo, Some(&state))?;
    }
    Ok(changed)
}

pub(super) fn save_state(repo: &Repo, state: Option<&PartialState>) -> Result<(), Error> {
    let file = repo.git_dir().join(STATE_FILE);
    match state {
        Some(s) => {
            let json = serde_json::to_vec_pretty(s).expect("state serializes");
            crate::atomic_file::write_atomic(&file, &json, true).map_err(read_err)
        }
        None => match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(read_err(e)),
            _ => Ok(()),
        },
    }
}

fn sanitize_path_entry(raw: &str) -> Result<String, Error> {
    let normalized = raw.trim().replace('\\', "/");
    let stripped = normalized
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_owned();
    if stripped.starts_with('-') || !is_repo_path(&stripped) {
        return Err(Error::Refused(format!("invalid partial-LFS path: {raw:?}")));
    }
    Ok(stripped)
}

fn sanitize_path_list(items: &[String]) -> Result<Vec<String>, Error> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let clean = sanitize_path_entry(trimmed)?;
        if seen.insert(clean.clone()) {
            out.push(clean);
        }
    }
    Ok(out)
}

pub(super) fn sanitize_state(state: &PartialState) -> Result<PartialState, Error> {
    Ok(PartialState {
        build_scenes: state.build_scenes,
        scenes: sanitize_path_list(&state.scenes)?,
        kept: sanitize_path_list(&state.kept)?,
        off: sanitize_path_list(&state.off)?,
        lean: sanitize_path_list(&state.lean)?,
        seen: state.seen.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_state_a_newer_gitgud_wrote() {
        let state: PartialState =
            serde_json::from_str(r#"{"buildScenes":true,"kept":["Assets/A"],"budget":3}"#).unwrap();
        assert!(state.build_scenes);
        assert_eq!(state.kept, ["Assets/A"]);
        assert!(state.lean.is_empty());
    }

    #[test]
    fn save_seen_appends_only_new_packs_and_skips_non_partial_repos() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let loaded = crate::repo::open(repo.path()).unwrap();

        assert!(!save_seen(&loaded, &["PackA".into()]).unwrap());
        save(&loaded, &PartialState::build()).unwrap();
        assert!(save_seen(&loaded, &["PackA".into(), "PackB".into()]).unwrap());
        assert!(!save_seen(&loaded, &["PackA".into()]).unwrap());
        assert_eq!(
            load_state(&loaded).unwrap().unwrap().seen,
            ["PackA", "PackB"]
        );
    }

    #[test]
    fn saves_clean_paths_and_refuses_one_outside_the_repo() {
        let repo = crate::testing::TestRepo::init();
        let loaded = crate::repo::open(repo.path()).unwrap();
        let kept = |paths: &[&str]| PartialState {
            kept: paths.iter().map(|&p| p.into()).collect(),
            ..PartialState::default()
        };
        save(
            &loaded,
            &kept(&[r"Assets\Boats", "./Assets/Boats/", " ", "Assets/A"]),
        )
        .unwrap();
        let clean = kept(&["Assets/Boats", "Assets/A"]);
        assert_eq!(load_state(&loaded).unwrap().unwrap(), clean);
        for bad in ["../out", "--all", "C:/x"] {
            assert!(
                matches!(save(&loaded, &kept(&[bad])), Err(Error::Refused(_))),
                "{bad}"
            );
        }
        assert_eq!(load_state(&loaded).unwrap().unwrap(), clean);
    }
}
