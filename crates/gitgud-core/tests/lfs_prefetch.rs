use std::path::Path;

use gitgud_core::image::Version;
use gitgud_core::remote::{PullOutcome, PullStrategy};
use gitgud_core::session::Session;
use gitgud_core::task::Progress;
use gitgud_core::testing::TestRepo;

const ATTRIBUTES: &str = "*.bin filter=lfs diff=lfs merge=lfs -text\n";

/// `local` tracks `origin/main` of a bare origin; `other` pushes LFS files to it.
fn with_lfs_remote() -> (TestRepo, tempfile::TempDir, TestRepo) {
    let other = TestRepo::init();
    other.git(&["lfs", "install", "--local"]);
    other
        .write(".gitattributes", ATTRIBUTES)
        .write("base.bin", "base bytes")
        .commit_all("base");
    let origin = tempfile::tempdir().unwrap();
    let bare = origin.path().join("origin.git");
    std::process::Command::new("git")
        .args(["init", "-q", "--bare", "-b", "main"])
        .arg(&bare)
        .status()
        .unwrap();
    other.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    other.git(&["push", "-q", "origin", "main"]);

    let local = TestRepo::init();
    local.git(&["lfs", "install", "--local"]);
    local.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    local.git(&["fetch", "-q", "origin"]);
    local.git(&["checkout", "-q", "-B", "main", "--track", "origin/main"]);
    (local, origin, other)
}

fn lfs_objects(repo: &Path) -> usize {
    walk(&repo.join(".git/lfs/objects"))
}

fn walk(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| {
                if e.path().is_dir() {
                    walk(&e.path())
                } else {
                    1
                }
            })
            .sum()
    })
}

#[test]
fn a_scenes_lfs_files_at_another_commit_come_down_in_one_batch() {
    let (local, _origin, other) = with_lfs_remote();
    other
        .write("one.bin", "first scene bytes")
        .write("two.bin", "second scene bytes")
        .commit_all("art");
    other.git(&["push", "-q", "origin", "main"]);
    local.git(&["fetch", "-q", "origin"]);
    let upstream = local.git(&["rev-parse", "origin/main"]).trim().to_owned();
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    assert_eq!(
        lfs_objects(local.path()),
        1,
        "only the checked-out base.bin"
    );
    let paths = ["one.bin", "two.bin", "base.bin", "gone.bin"].map(String::from);

    let at = Version::Commit(upstream);
    assert_eq!(session.fetch_lfs_objects(id, &at, &paths).unwrap(), 2);
    assert_eq!(lfs_objects(local.path()), 3);
    assert_eq!(
        session.fetch_lfs_objects(id, &at, &paths).unwrap(),
        0,
        "all here"
    );
}

#[test]
fn a_pull_downloads_the_lfs_files_before_it_checks_them_out() {
    let (local, _origin, other) = with_lfs_remote();
    other
        .write("one.bin", "first new bytes")
        .write("two.bin", "second new bytes")
        .commit_all("art");
    other.git(&["push", "-q", "origin", "main"]);
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    let mut seen: Vec<Progress> = Vec::new();

    let pulled = session
        .pull(id, PullStrategy::Auto, false, |p| seen.push(p))
        .unwrap();

    assert_eq!(pulled.outcome, PullOutcome::FastForwarded);
    let last = seen
        .iter()
        .rfind(|p| p.phase == "Downloading LFS files")
        .unwrap_or_else(|| panic!("{seen:?}"));
    assert_eq!((last.done, last.total, last.percent), (2, 2, 100));
    let bytes = last.bytes.as_ref().unwrap();
    let size = ("first new bytes".len() + "second new bytes".len()) as u64;
    assert_eq!((bytes.done, bytes.total), (size, size));
    let mut steps: Vec<&str> = seen.iter().map(|p| p.phase.as_str()).collect();
    steps.dedup();
    let steps: Vec<&str> = steps
        .into_iter()
        .filter(|s| {
            [
                "Fetching origin",
                "Checking LFS files",
                "Downloading LFS files",
                "Saving undo snapshot",
                "Updating files",
                "Updating view",
            ]
            .contains(s)
        })
        .collect();
    assert_eq!(
        steps,
        [
            "Fetching origin",
            "Downloading LFS files",
            "Saving undo snapshot",
            "Updating files",
            "Saving undo snapshot",
            "Updating view",
        ]
    );
    assert_eq!(
        std::fs::read_to_string(local.path().join("two.bin")).unwrap(),
        "second new bytes"
    );
}

#[test]
fn the_background_prefetch_downloads_only_what_the_upstream_brings() {
    let (local, _origin, other) = with_lfs_remote();
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    assert!(
        !session.prefetch_upstream_lfs(id).unwrap(),
        "nothing to pull, nothing to download"
    );

    other.write("new.bin", "upstream bytes").commit_all("art");
    other.git(&["push", "-q", "origin", "main"]);
    local.git(&["fetch", "-q", "origin"]);
    let before = lfs_objects(local.path());

    assert!(session.prefetch_upstream_lfs(id).unwrap());

    assert_eq!(lfs_objects(local.path()), before + 1);
    assert!(
        !local.path().join("new.bin").exists(),
        "the work tree waits for the pull"
    );
}

#[test]
fn a_repo_without_lfs_pulls_without_asking_git_lfs() {
    let (local, _origin, other) = with_lfs_remote();
    other.git(&["rm", "-q", ".gitattributes"]);
    other.write("plain.txt", "text").commit_all("no more lfs");
    other.git(&["push", "-q", "origin", "main"]);
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    let mut seen: Vec<Progress> = Vec::new();

    session
        .pull(id, PullStrategy::Auto, false, |p| seen.push(p))
        .unwrap();

    assert!(seen.iter().all(|p| !p.phase.contains("LFS")), "{seen:?}");
    assert!(local.path().join("plain.txt").exists());
}

#[test]
fn a_pull_whose_lfs_files_are_already_here_skips_the_download() {
    let (local, _origin, other) = with_lfs_remote();
    other.write("new.bin", "upstream bytes").commit_all("art");
    other.git(&["push", "-q", "origin", "main"]);
    local.git(&["fetch", "-q", "origin"]);
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    assert!(session.prefetch_upstream_lfs(id).unwrap());
    let mut seen: Vec<Progress> = Vec::new();

    session
        .pull(id, PullStrategy::Auto, false, |p| seen.push(p))
        .unwrap();

    assert!(
        seen.iter().all(|p| !p.phase.contains("LFS")),
        "hydrated LFS objects skip both checking and downloading: {seen:?}"
    );
    assert_eq!(
        std::fs::read_to_string(local.path().join("new.bin")).unwrap(),
        "upstream bytes"
    );
}
