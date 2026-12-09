use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use crate::repo::{Error, Repo, Status};
use crate::state_file::StateFile;

const FILE: &str = "reviewed.json";

/// Load, change and save happen under this lock: two quick ticks must not lose one.
static LOCK: Mutex<()> = Mutex::new(());

/// Changed files ticked as reviewed (R20 W1), kept in `.git/gitgud/reviewed.json` with each file's
/// size and modified time at the tick: a file that changes again loses its tick, and so does one
/// that is no longer changed (committed or discarded).
///
/// # Errors
/// The record can't be read or written.
pub fn reviewed(repo: &Repo, status: &Status) -> Result<Vec<String>, Error> {
    let _held = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let file = StateFile::new(repo, FILE);
    let mut ticks: BTreeMap<String, String> = file.load()?.unwrap_or_default();
    let before = ticks.len();
    let changed: HashSet<&str> = status.entries.iter().map(|e| e.path.as_str()).collect();
    ticks.retain(|path, mark| {
        changed.contains(path.as_str()) && *mark == fingerprint(repo.root(), path)
    });
    if ticks.len() != before {
        save(&file, &ticks)?;
    }
    Ok(ticks.into_keys().collect())
}

/// Ticks (`on`) or clears `paths`, then returns the ticked files as [`reviewed`] does.
///
/// # Errors
/// As [`reviewed`].
pub fn set_reviewed(
    repo: &Repo,
    status: &Status,
    paths: &[String],
    on: bool,
) -> Result<Vec<String>, Error> {
    {
        let _held = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let file = StateFile::new(repo, FILE);
        let mut ticks: BTreeMap<String, String> = file.load()?.unwrap_or_default();
        for path in paths {
            if on {
                ticks.insert(path.clone(), fingerprint(repo.root(), path));
            } else {
                ticks.remove(path);
            }
        }
        save(&file, &ticks)?;
    }
    reviewed(repo, status)
}

fn save(file: &StateFile, ticks: &BTreeMap<String, String>) -> Result<(), Error> {
    if ticks.is_empty() {
        file.forget()
    } else {
        file.save(ticks)
    }
}

/// The work-tree file's size and modified time; "gone" for a deleted one.
fn fingerprint(root: &Path, path: &str) -> String {
    let Ok(meta) = std::fs::metadata(root.join(path)) else {
        return "gone".to_owned();
    };
    let nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{}:{nanos}", meta.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestRepo;

    fn status(t: &TestRepo) -> (Repo, Status) {
        let repo = crate::repo::open(t.path()).unwrap();
        let status = repo.status().unwrap();
        (repo, status)
    }

    #[test]
    fn a_tick_lasts_until_the_file_changes_again() {
        let t = TestRepo::init();
        t.write("a.cs", "1\n")
            .write("b.cs", "1\n")
            .commit_all("init");
        t.write("a.cs", "2\n").write("b.cs", "2\n");
        let (repo, st) = status(&t);
        let ticked = set_reviewed(&repo, &st, &["a.cs".into(), "b.cs".into()], true).unwrap();
        assert_eq!(ticked, ["a.cs", "b.cs"]);
        assert_eq!(reviewed(&repo, &st).unwrap(), ["a.cs", "b.cs"]);

        t.write("a.cs", "3 and longer\n");
        let (repo, st) = status(&t);
        assert_eq!(reviewed(&repo, &st).unwrap(), ["b.cs"]);
        assert_eq!(
            set_reviewed(&repo, &st, &["b.cs".into()], false).unwrap(),
            Vec::<String>::new()
        );
        assert!(!repo.gix().git_dir().join("gitgud").join(FILE).exists());
    }

    #[test]
    fn deleted_files_keep_their_tick_and_committed_ones_lose_it() {
        let t = TestRepo::init();
        t.write("gone.cs", "1\n")
            .write("kept.cs", "1\n")
            .commit_all("init");
        t.remove("gone.cs").write("kept.cs", "2\n");
        let (repo, st) = status(&t);
        set_reviewed(&repo, &st, &["gone.cs".into(), "kept.cs".into()], true).unwrap();

        t.commit_all("kept");
        t.write("other.cs", "new\n");
        let (repo, st) = status(&t);
        assert_eq!(reviewed(&repo, &st).unwrap(), Vec::<String>::new());

        t.remove("kept.cs");
        let (repo, st) = status(&t);
        set_reviewed(&repo, &st, &["kept.cs".into()], true).unwrap();
        assert_eq!(reviewed(&repo, &st).unwrap(), ["kept.cs"]);
    }
}
