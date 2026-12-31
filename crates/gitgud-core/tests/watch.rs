use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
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

/// A session watching a Unity-like repo where `files` are committed.
fn watched_session(files: &[&str]) -> (TestRepo, Session, u32, Receiver<()>) {
    let repo = unity_like();
    for file in files {
        repo.write(file, "base");
    }
    repo.commit_all("files");
    let session = Session::default();
    let (id, rx) = open_watched(&session, &repo);
    // Opening refreshes the index's stats, which can still be reported.
    while !stays_quiet(&rx) {}
    (repo, session, id, rx)
}

fn open_watched(session: &Session, repo: &TestRepo) -> (u32, Receiver<()>) {
    let (tx, rx) = mpsc::channel();
    let id = session
        .open_watched(repo.path(), move |_| {
            let _ = tx.send(());
        })
        .unwrap()
        .id;
    std::thread::sleep(Duration::from_millis(100));
    (id, rx)
}

fn fires(rx: &Receiver<()>) -> bool {
    rx.recv_timeout(FIRES_WITHIN).is_ok()
}

fn stays_quiet(rx: &Receiver<()>) -> bool {
    // Not `is_err`: a watcher that died is quiet too.
    rx.recv_timeout(QUIET) == Err(RecvTimeoutError::Timeout)
}

/// Waits for the callback that brings `paths`: a late one from an earlier change may come first.
fn fires_with(session: &Session, id: u32, rx: &Receiver<()>, paths: &[&str]) {
    let mut shown = Vec::new();
    while shown != paths {
        assert!(fires(rx), "shows {shown:?} instead of {paths:?}");
        let status = session.repo_status(id).unwrap();
        shown = status.entries.into_iter().map(|e| e.path).collect();
    }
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
fn an_ignored_top_level_folder_is_watched_while_git_follows_a_file_in_it() {
    let repo = unity_like();
    repo.write("Temp/version.txt", "1");
    repo.git(&["add", "-f", "Temp/version.txt"]);
    repo.commit_all("a file git follows");
    let (_w, rx) = watch(&repo);

    repo.write("Temp/version.txt", "2");
    assert!(fires(&rx), "followed when the watch started");
    while !stays_quiet(&rx) {}

    repo.git(&["add", "-f", "Library/cache.bin"]);
    assert!(fires(&rx));
    while !stays_quiet(&rx) {}
    repo.write("Library/cache.bin", "2");
    assert!(fires(&rx), "followed since");
}

#[test]
fn ignored_folders_deeper_in_the_tree_dont_fire() {
    let repo = TestRepo::init();
    repo.write(".gitignore", "Library/\n")
        .write("Game/Assets/Main.unity", "scene")
        .write("Game/Library/Kept/tracked.txt", "kept")
        .write("Game/Library/Artifacts/a1/cache.bin", "x");
    repo.git(&["add", "-f", "Game/Library/Kept/tracked.txt"]);
    repo.commit_all("init");
    let (_w, rx) = watch(&repo);

    repo.write("Game/Library/Artifacts/a1/cache.bin", "y")
        .write("Game/Library/Artifacts/b2/new.bin", "z");
    assert!(stays_quiet(&rx), "Game/Library/Artifacts is ignored");

    repo.write("Game/Library/Kept/tracked.txt", "edited");
    assert!(fires(&rx), "git follows this one all the same");
    assert!(stays_quiet(&rx));

    repo.write(".gitignore", "# nothing\n");
    assert!(fires(&rx));
    repo.write("Game/Library/Artifacts/a1/cache.bin", "w");
    assert!(fires(&rx), "not ignored any more");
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
fn a_top_level_folder_deleted_and_made_again_is_still_watched() {
    let repo = unity_like();
    let (_w, rx) = watch(&repo);

    std::fs::remove_dir_all(repo.path().join("Assets")).unwrap();
    assert!(fires(&rx));
    while !stays_quiet(&rx) {}
    std::fs::create_dir(repo.path().join("Assets")).unwrap();
    assert!(fires(&rx));
    while !stays_quiet(&rx) {}

    repo.write("Assets/new.txt", "hi");
    assert!(fires(&rx), "a file inside the folder made again is seen");
}

#[test]
fn a_fetch_that_fails_halfway_still_shows_what_it_brought() {
    let (repo, session, id, rx) = watched_session(&["a.txt"]);
    let other = TestRepo::init();
    other.write("b.txt", "b").commit_all("theirs");
    repo.git(&["remote", "add", "good", other.path().to_str().unwrap()]);
    repo.git(&["remote", "add", "zbroken", "./nowhere"]);
    while !stays_quiet(&rx) {}
    session.refresh(id).unwrap();

    session.fetch(id, false).unwrap_err();
    assert!(fires(&rx), "the view is told to read again");
    let rows = session.graph_rows(id, 0, 10).unwrap();
    assert!(
        format!("{rows:?}").contains("theirs"),
        "the graph has the commit the working remote brought"
    );
}

#[test]
fn changes_made_while_paused_are_reported_once_the_pause_ends() {
    let repo = unity_like();
    let (w, rx) = watch(&repo);

    {
        let _paused = w.pause();
        repo.write("Assets/a.txt", "x");
        assert!(stays_quiet(&rx), "nothing while paused");
    }

    assert!(fires(&rx));
    assert!(stays_quiet(&rx));
}

#[test]
fn a_commit_from_outside_during_a_fetch_is_reported_once_it_ends() {
    let repo = unity_like();
    let (w, rx) = watch(&repo);

    {
        let _fetching = w.pause_refs();
        repo.git(&["commit", "-q", "--allow-empty", "-m", "outside"]);
        assert!(stays_quiet(&rx), "held while the refs are paused");
    }

    assert!(fires(&rx), "reported when the fetch ends");
    assert!(stays_quiet(&rx));
}

#[test]
fn a_commit_from_outside_during_a_write_is_reported_once_it_ends() {
    let repo = unity_like();
    let (w, rx) = watch(&repo);

    {
        let _pruning = w.pause();
        repo.git(&["commit", "-q", "--allow-empty", "-m", "outside"]);
        assert!(stays_quiet(&rx), "held while paused");
    }

    assert!(fires(&rx), "reported when the write ends");
    assert!(stays_quiet(&rx));
}

#[test]
fn refs_a_fetch_moves_are_not_reported_after_it() {
    let repo = unity_like();
    let (w, rx) = watch(&repo);

    {
        let _fetching = w.pause_refs();
        repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        std::thread::sleep(QUIET);
    }

    assert!(stays_quiet(&rx));
}

#[test]
fn a_quiet_refs_pause_leaves_index_moves_to_its_owner() {
    let repo = unity_like();
    let (w, rx) = watch(&repo);

    {
        let _refreshing = w.pause_refs_quiet();
        repo.git(&["update-index", "-q", "--refresh"]);
        repo.git(&["commit", "-q", "--allow-empty", "-m", "outside"]);
        std::thread::sleep(QUIET);
    }

    assert!(stays_quiet(&rx));
}

#[test]
fn a_file_edited_during_a_write_shows_in_the_status_after_it() {
    let (repo, session, id, _rx) = watched_session(&["Assets/a.txt", "Assets/b.txt"]);
    assert!(session.repo_status(id).unwrap().entries.is_empty());
    repo.write("Assets/a.txt", "mine");
    std::thread::sleep(DEBOUNCE * 3);
    assert_eq!(session.repo_status(id).unwrap().entries.len(), 1);

    let a = ["Assets/a.txt".to_owned()];
    session
        .write_destructive(id, "Stage Assets/a.txt", &a, |r, git| {
            r.stage(git, &a)?;
            repo.write("Assets/b.txt", "saved in an editor meanwhile");
            std::thread::sleep(DEBOUNCE * 3);
            Ok(())
        })
        .unwrap();

    let paths: Vec<String> = session
        .repo_status(id)
        .unwrap()
        .entries
        .into_iter()
        .map(|e| e.path)
        .collect();
    assert_eq!(paths, ["Assets/a.txt", "Assets/b.txt"]);
}

#[test]
fn a_write_that_fails_halfway_is_reported_as_a_change() {
    let (repo, session, id, rx) = watched_session(&["Assets/a.txt"]);

    let failed = session.write(id, "Check out other", |_, _| {
        repo.git(&["checkout", "-q", "-b", "other"]);
        Err(repo::Error::Refused("a hook said no".into()))
    });

    assert!(failed.is_err());
    assert!(fires(&rx), "the view must hear that HEAD moved");
    session.refresh(id).unwrap();
    let state = session.repo_state(id).unwrap();
    assert_eq!(
        state.status.head,
        repo::Head::Branch {
            name: "other".into()
        }
    );
}

// A background download that fails offline is retried at each status read.
#[test]
fn a_write_that_fails_without_changing_anything_is_not_reported() {
    let (_repo, session, id, rx) = watched_session(&["Assets/a.txt"]);

    session
        .write(id, "Download", |_, _| {
            Err(repo::Error::Refused("offline".into()))
        })
        .unwrap_err();

    assert!(stays_quiet(&rx));
}

#[test]
fn files_changed_by_a_write_that_fails_are_reported() {
    let (repo, session, id, rx) = watched_session(&["Assets/a.txt"]);

    session
        .write(id, "Commit", |_, _| {
            repo.write("Assets/a.txt", "formatted by a hook");
            std::thread::sleep(DEBOUNCE * 3);
            Err(repo::Error::Refused("a hook said no".into()))
        })
        .unwrap_err();

    assert!(fires(&rx));
}

#[test]
fn a_write_whose_result_was_read_is_not_reported_again() {
    let (repo, session, id, rx) = watched_session(&["Assets/a.txt"]);

    session
        .write(id, "Edit", |_, _| {
            repo.write("Assets/a.txt", "changed by the write");
            std::thread::sleep(DEBOUNCE * 3);
            Ok(())
        })
        .unwrap();
    assert_eq!(session.repo_state(id).unwrap().status.entries.len(), 1);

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
    let (id, rx) = open_watched(&session, &repo);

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

    let (watched_id, rx) = open_watched(&session, &repo);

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
    let (id, rx) = open_watched(&session, &repo);

    // Seed clean watched cache.
    assert!(session.repo_status(id).unwrap().entries.is_empty());

    // Modify tracked file: watcher patches incrementally.
    repo.write("Assets/Sub/tracked.txt", "dirty\n");
    fires_with(&session, id, &rx, &["Assets/Sub/tracked.txt"]);

    // Add untracked file: watcher adds it to cached status without losing tracked edit.
    repo.write("Assets/untracked.tmp", "temp\n");
    let both = ["Assets/Sub/tracked.txt", "Assets/untracked.tmp"];
    fires_with(&session, id, &rx, &both);

    // Revert tracked edit on disk: watcher removes it cleanly.
    repo.write("Assets/Sub/tracked.txt", "base\n");
    fires_with(&session, id, &rx, &["Assets/untracked.tmp"]);

    // Delete tracked file on disk: reports deleted.
    std::fs::remove_file(repo.path().join("Assets/Sub/tracked.txt")).unwrap();
    fires_with(&session, id, &rx, &both);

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
    fires_with(&session, id, &rx, &[".gitignore"]);
}
