use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use gitgud_core::repo;
use gitgud_core::scene_watch::UnityScenesWatcher;
use gitgud_core::session::Session;
use gitgud_core::testing::TestRepo;
use gitgud_core::watch::{DEBOUNCE, RepoWatcher};

const FIRES_WITHIN: Duration = Duration::from_secs(5);
/// Long enough that a missed debounce would have fired.
const QUIET: Duration = Duration::from_millis(800);

fn unity_like() -> TestRepo {
    let repo = TestRepo::init();
    repo.write(".gitignore", "Library/\nTemp/\n*.log\n")
        .write("Assets/Scenes/Main.unity", "scene")
        .write("ProjectSettings/ProjectVersion.txt", "6000.0")
        .commit_all("init");
    repo.write("Library/cache.bin", "x");
    repo
}

fn watch(repo: &TestRepo) -> (RepoWatcher, Receiver<()>) {
    let (tx, rx) = mpsc::channel();
    let r = Arc::new(repo::open(repo.path()).unwrap());
    let w = RepoWatcher::start(r, move || {
        let _ = tx.send(());
    })
    .unwrap();
    // Let the OS watches settle before the test touches anything.
    std::thread::sleep(Duration::from_millis(100));
    (w, rx)
}

fn fires(rx: &Receiver<()>) -> bool {
    rx.recv_timeout(FIRES_WITHIN).is_ok()
}

fn stays_quiet(rx: &Receiver<()>) -> bool {
    rx.recv_timeout(QUIET).is_err()
}

#[test]
fn a_file_edit_deep_in_the_tree_fires_once() {
    let repo = unity_like();
    let (_w, rx) = watch(&repo);

    repo.write("Assets/Scenes/Main.unity", "edited");

    assert!(fires(&rx));
    assert!(stays_quiet(&rx), "one edit, one callback");
}

#[test]
fn a_burst_of_writes_is_one_callback() {
    let repo = unity_like();
    let dir = repo.path().join("Assets/gen");
    std::fs::create_dir_all(&dir).unwrap();
    let (_w, rx) = watch(&repo);

    let started = std::time::Instant::now();
    for i in 0..50 {
        std::fs::write(dir.join(format!("f{i}.txt")), "x").unwrap();
    }
    let elapsed = started.elapsed();

    assert!(fires(&rx));
    let extra = std::iter::from_fn(|| rx.recv_timeout(QUIET).ok()).count();
    let total = 1 + extra;
    let max_callbacks = 2usize.saturating_add(
        usize::try_from(elapsed.as_millis() / DEBOUNCE.as_millis()).unwrap_or(usize::MAX),
    );
    assert!(
        total <= max_callbacks && total < 10,
        "50 writes in {elapsed:?} produced {total} callbacks (limit {max_callbacks})"
    );
}

fn watch_scenes(repo: &TestRepo) -> (Option<UnityScenesWatcher>, Receiver<()>) {
    let (tx, rx) = mpsc::channel();
    let w = UnityScenesWatcher::start(repo.path(), move || {
        let _ = tx.send(());
    })
    .unwrap();
    std::thread::sleep(Duration::from_millis(100));
    (w, rx)
}

#[test]
fn a_scene_opened_in_unity_fires_the_scenes_callback_only() {
    let repo = unity_like();
    let (_w, rx) = watch(&repo);
    let (scenes, scenes_rx) = watch_scenes(&repo);
    assert!(scenes.is_some());

    repo.write(
        "Library/LastSceneManagerSetup.txt",
        "path: Assets/Scenes/Main.unity",
    );

    assert!(fires(&scenes_rx));
    assert!(stays_quiet(&scenes_rx), "one write, one callback");
    assert!(stays_quiet(&rx), "Library/ stays out of the repo refresh");
}

#[test]
fn other_library_files_do_not_fire_the_scenes_callback() {
    let repo = unity_like();
    let (_w, rx) = watch_scenes(&repo);

    for i in 0..20 {
        repo.write(&format!("Library/b{i}.bin"), "y");
        repo.write(&format!("Library/Artifacts/a{i}.bin"), "x");
    }

    assert!(stays_quiet(&rx));
}

#[test]
fn a_library_created_later_is_watched_from_then_on() {
    let repo = TestRepo::init();
    repo.write("ProjectSettings/ProjectVersion.txt", "6000.0")
        .commit_all("init");
    let (w, rx) = watch_scenes(&repo);
    assert!(w.is_some());

    std::fs::create_dir(repo.path().join("Library")).unwrap();
    // Unity fills Library/ for a while before it opens a scene.
    std::thread::sleep(Duration::from_millis(300));
    assert!(stays_quiet(&rx), "a new Library/ is not a scene open");
    repo.write("Library/LastSceneManagerSetup.txt", "x");

    assert!(fires(&rx));
}

#[test]
fn no_scenes_watch_outside_a_unity_project() {
    let plain = TestRepo::init();
    plain.write("Library/LastSceneManagerSetup.txt", "x");
    assert!(watch_scenes(&plain).0.is_none());
}

#[test]
fn ignored_top_level_folders_are_not_watched() {
    let repo = unity_like();
    let (_w, rx) = watch(&repo);

    for i in 0..20 {
        repo.write(&format!("Library/Artifacts/a{i}.bin"), "x");
        repo.write(&format!("Library/b{i}.bin"), "y");
    }

    assert!(stays_quiet(&rx), "Library/ is ignored");
}

#[test]
fn a_commit_from_outside_fires() {
    let repo = unity_like();
    let (_w, rx) = watch(&repo);

    repo.git(&["commit", "-q", "--allow-empty", "-m", "outside"]);

    assert!(fires(&rx));
}

#[test]
fn a_new_branch_or_tag_fires() {
    let repo = unity_like();
    let (_w, rx) = watch(&repo);

    repo.git(&["branch", "topic"]);
    assert!(fires(&rx));
    assert!(stays_quiet(&rx));

    repo.git(&["tag", "v1"]);
    assert!(fires(&rx));
}

#[test]
fn a_new_top_level_folder_is_watched_from_then_on() {
    let repo = unity_like();
    let (_w, rx) = watch(&repo);

    std::fs::create_dir(repo.path().join("Docs")).unwrap();
    assert!(fires(&rx));
    assert!(stays_quiet(&rx));

    repo.write("Docs/readme.md", "hi");
    assert!(fires(&rx), "a file inside the new folder is seen");
}

#[test]
fn paused_changes_are_not_reported() {
    let repo = unity_like();
    let (w, rx) = watch(&repo);

    {
        let _paused = w.pause();
        repo.write("Assets/a.txt", "x");
        std::thread::sleep(DEBOUNCE * 5);
    }

    assert!(stays_quiet(&rx));
}

#[test]
fn dropping_the_watcher_stops_callbacks() {
    let repo = unity_like();
    let (w, rx) = watch(&repo);
    drop(w);

    repo.write("Assets/a.txt", "x");

    assert!(rx.recv_timeout(QUIET).is_err());
}

#[test]
fn session_writes_do_not_echo_through_the_watcher() {
    let repo = unity_like();
    repo.write("Assets/a.txt", "x");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let (tx, rx) = mpsc::channel();
    session
        .watch(id, move || {
            let _ = tx.send(());
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));

    let opened = session
        .write(id, "Stage Assets/a.txt", |r, git| {
            r.stage(git, &["Assets/a.txt".to_owned()])
        })
        .unwrap();

    assert_eq!(opened.id, id);
    assert_eq!(
        repo.git(&["diff", "--cached", "--name-only"]).trim(),
        "Assets/a.txt"
    );
    // git's own index write may land just after the pause ends; at most one
    // late, harmless callback, never a stream.
    let echoes = std::iter::from_fn(|| rx.recv_timeout(QUIET).ok())
        .take(5)
        .count();
    assert!(echoes <= 1, "{echoes} callbacks after a paused write");

    session.close(id).unwrap();
    repo.write("Assets/b.txt", "y");
    assert!(rx.recv_timeout(QUIET).is_err(), "closing stops the watch");
}

#[test]
fn watched_session_caches_status_across_readers_until_disk_edit_or_write_and_unwatched_does_not() {
    let repo = unity_like();
    let session = Session::default();
    let unwatched_id = session.open(repo.path()).unwrap().id;
    assert!(
        session
            .repo_status(unwatched_id)
            .unwrap()
            .entries
            .is_empty()
    );

    // Unwatched session must always see direct disk edits immediately.
    repo.write("Assets/unwatched.txt", "direct\n");
    let direct = session.repo_status(unwatched_id).unwrap();
    assert_eq!(direct.entries.len(), 1);

    let watched_id = session.open(repo.path()).unwrap().id;
    let (tx, rx) = mpsc::channel();
    session
        .watch(watched_id, move || {
            let _ = tx.send(());
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));

    let s1 = session.repo_status(watched_id).unwrap();
    let s2 = session.repo_status(watched_id).unwrap();
    assert_eq!(s1, s2);
    assert!(session.unity_meta_issues(watched_id).is_ok());

    // Outside edit bumps worktree_epoch immediately before debounce finishes.
    repo.write("Assets/edited.txt", "edited\n");
    assert!(fires(&rx));
    let s3 = session.repo_status(watched_id).unwrap();
    assert_eq!(s3.entries.len(), 2);

    // Session write invalidates cache and shows updated staged state.
    session
        .stage(watched_id, &["Assets/edited.txt".to_owned()])
        .unwrap();
    let s4 = session.repo_status(watched_id).unwrap();
    let staged = s4
        .entries
        .iter()
        .find(|e| e.path == "Assets/edited.txt")
        .unwrap();
    assert!(staged.index.is_some());
}

#[test]
fn watcher_patches_file_edits_reverts_subdir_deletes_and_gitignore_rescan() {
    let repo = unity_like();
    repo.write("Assets/Sub/tracked.txt", "base\n");
    repo.git(&["add", "Assets/Sub/tracked.txt"]);
    repo.commit_all("track sub");

    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let (tx, rx) = mpsc::channel();
    session
        .watch(id, move || {
            let _ = tx.send(());
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));

    // Seed clean watched cache.
    assert!(session.repo_status(id).unwrap().entries.is_empty());

    // Modify tracked file: watcher patches incrementally.
    repo.write("Assets/Sub/tracked.txt", "dirty\n");
    assert!(fires(&rx));
    let s1 = session.repo_status(id).unwrap();
    assert_eq!(s1.entries.len(), 1, "{:?}", s1.entries);
    assert_eq!(s1.entries[0].path, "Assets/Sub/tracked.txt");

    // Add untracked file: watcher adds it to cached status without losing tracked edit.
    repo.write("Assets/untracked.tmp", "temp\n");
    assert!(fires(&rx));
    let s2 = session.repo_status(id).unwrap();
    assert_eq!(s2.entries.len(), 2, "{:?}", s2.entries);

    // Revert tracked edit on disk: watcher removes it cleanly.
    repo.write("Assets/Sub/tracked.txt", "base\n");
    assert!(fires(&rx));
    let s3 = session.repo_status(id).unwrap();
    assert_eq!(s3.entries.len(), 1);
    assert_eq!(s3.entries[0].path, "Assets/untracked.tmp");

    // Delete tracked file on disk: reports deleted.
    std::fs::remove_file(repo.path().join("Assets/Sub/tracked.txt")).unwrap();
    assert!(fires(&rx));
    let s4 = session.repo_status(id).unwrap();
    assert_eq!(s4.entries.len(), 2);

    // Stage, unstage, and discard via Session preserve incremental status accuracy.
    session
        .stage(id, &["Assets/Sub/tracked.txt".to_owned()])
        .unwrap();
    let staged = session.repo_status(id).unwrap();
    assert!(
        staged
            .entries
            .iter()
            .find(|e| e.path == "Assets/Sub/tracked.txt")
            .unwrap()
            .index
            .is_some()
    );

    session
        .unstage(id, &["Assets/Sub/tracked.txt".to_owned()])
        .unwrap();
    session
        .discard(id, &["Assets/Sub/tracked.txt".to_owned()])
        .unwrap();
    assert_eq!(session.repo_status(id).unwrap().entries.len(), 1);

    // Ignore rule added in .gitignore forces a full rescan so untracked.tmp disappears.
    repo.write(".gitignore", "Library/\nTemp/\n*.log\n*.tmp\n");
    assert!(fires(&rx));
    let after_ignore = session.repo_status(id).unwrap();
    assert_eq!(after_ignore.entries.len(), 1);
    assert_eq!(after_ignore.entries[0].path, ".gitignore");
}
