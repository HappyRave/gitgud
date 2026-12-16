use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use gitgud_core::testing::TestRepo;
use gitgud_core::worktree::{HunkHeader, Side};

fn paths(ps: &[&str]) -> Vec<String> {
    ps.iter().map(|p| (*p).to_owned()).collect()
}

fn cached(repo: &TestRepo) -> String {
    repo.git(&["diff", "--cached", "--name-only"])
        .trim()
        .to_owned()
}

/// The names of the op log's copies of the index, sorted.
fn index_copies(oplog: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(oplog)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".index"))
        .collect();
    names.sort();
    names
}

fn head(repo: &TestRepo) -> String {
    repo.git(&["rev-parse", "HEAD"]).trim().to_owned()
}

fn setup() -> (TestRepo, Session, u32) {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n")
        .write("b.txt", "b\n")
        .commit_all("init");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    (repo, session, id)
}

#[test]
fn undo_and_redo_a_stage() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "changed\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();
    assert_eq!(cached(&repo), "a.txt");

    let undone = session.undo(id).unwrap();
    assert_eq!(undone.action, "Stage a.txt");
    assert_eq!(cached(&repo), "");
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "changed\n"
    );

    let redone = session.redo(id).unwrap();
    assert_eq!(redone.action, "Stage a.txt");
    assert_eq!(cached(&repo), "a.txt");
}

#[test]
fn undo_a_commit_keeps_the_changes_staged_and_redo_brings_it_back() {
    let (repo, session, id) = setup();
    let before = head(&repo);
    repo.write("a.txt", "changed\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();
    session
        .write(id, "Commit \"change a\"", |r, g| r.commit(g, "change a"))
        .unwrap();
    let committed = head(&repo);
    assert_ne!(committed, before);

    let undone = session.undo(id).unwrap();
    assert_eq!(undone.action, "Commit \"change a\"");
    assert_eq!(head(&repo), before);
    assert_eq!(
        cached(&repo),
        "a.txt",
        "the commit's changes are staged again"
    );
    assert_eq!(
        undone.opened.graph_version, 3,
        "graph rebuilt on stage (WIP row appears), commit, and undo"
    );
    assert!(
        repo.git(&["reflog", "-1", "main"])
            .contains("gitgud: undo Commit \"change a\"")
    );

    session.redo(id).unwrap();
    assert_eq!(head(&repo), committed);
    assert_eq!(cached(&repo), "");
}

#[test]
fn undoes_several_steps_newest_first() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n").write("b.txt", "2\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();
    session
        .write(id, "Stage b.txt", |r, g| r.stage(g, &paths(&["b.txt"])))
        .unwrap();

    assert_eq!(session.undo(id).unwrap().action, "Stage b.txt");
    assert_eq!(cached(&repo), "a.txt");
    assert_eq!(session.undo(id).unwrap().action, "Stage a.txt");
    assert_eq!(cached(&repo), "");
    assert!(
        session
            .undo(id)
            .unwrap_err()
            .to_string()
            .contains("nothing to undo")
    );

    assert_eq!(session.redo(id).unwrap().action, "Stage a.txt");
    assert_eq!(session.redo(id).unwrap().action, "Stage b.txt");
    assert!(
        session
            .redo(id)
            .unwrap_err()
            .to_string()
            .contains("nothing to redo")
    );
}

#[test]
fn a_new_action_after_undo_drops_the_redo() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n").write("b.txt", "2\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();
    session.undo(id).unwrap();
    session
        .write(id, "Stage b.txt", |r, g| r.stage(g, &paths(&["b.txt"])))
        .unwrap();

    assert!(session.redo(id).is_err());
    assert_eq!(session.undo(id).unwrap().action, "Stage b.txt");
    assert!(session.undo(id).is_err());
}

#[test]
fn undo_the_first_commit_returns_to_an_unborn_branch() {
    let repo = TestRepo::init();
    repo.write("first.txt", "1\n");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session
        .write(id, "Stage first.txt", |r, g| {
            r.stage(g, &paths(&["first.txt"]))
        })
        .unwrap();
    session
        .write(id, "Commit \"first\"", |r, g| r.commit(g, "first"))
        .unwrap();

    session.undo(id).unwrap();

    assert!(
        !repo.git_ok(&["rev-parse", "-q", "--verify", "HEAD"]),
        "main has no commit again"
    );
    assert_eq!(cached(&repo), "first.txt");
    session.redo(id).unwrap();
    assert_eq!(repo.git(&["log", "--format=%s"]).trim(), "first");
}

#[test]
fn undo_a_hunk_stage() {
    let (repo, session, id) = setup();
    let lines: String = (1..=20).map(|i| format!("l{i}\n")).collect();
    repo.write("f.txt", &lines).commit_all("f");
    repo.write(
        "f.txt",
        &lines.replace("l2\n", "two\n").replace("l18\n", "x\n"),
    );
    let open = session.get(id).unwrap();
    let hunk = HunkHeader::from(
        &open
            .repo
            .worktree_file_diff("f.txt", Side::Unstaged)
            .unwrap()
            .hunks[0],
    );
    session
        .write(id, "Stage hunk in f.txt", |r, g| {
            r.stage_hunk(g, "f.txt", hunk)
        })
        .unwrap();
    assert_eq!(cached(&repo), "f.txt");

    session.undo(id).unwrap();

    assert_eq!(cached(&repo), "");
}

#[test]
fn a_failed_action_is_not_recorded() {
    let (repo, session, id) = setup();
    let err = session
        .write(id, "Commit \"nothing\"", |r, g| r.commit(g, "nothing"))
        .unwrap_err();
    assert!(err.to_string().contains("nothing to commit"));

    assert!(
        session
            .undo(id)
            .unwrap_err()
            .to_string()
            .contains("nothing to undo")
    );
    let oplog = repo.path().join(".git/gitgud/oplog");
    let leftovers = index_copies(&oplog);
    assert!(
        leftovers.is_empty(),
        "no index copies left behind: {leftovers:?}"
    );
}

#[test]
fn refuses_to_undo_after_an_outside_commit() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "changed\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();
    repo.git(&["commit", "-q", "-m", "from a terminal"]);
    let tip = head(&repo);

    let err = session.undo(id).unwrap_err();

    assert!(err.to_string().contains("changed outside gitgud"), "{err}");
    assert_eq!(head(&repo), tip, "nothing moved");
}

#[test]
fn refuses_to_undo_after_outside_staging_but_not_after_a_mere_git_status() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "changed\n").write("b.txt", "also\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();

    // `git status` rewrites the index's stat data but stages nothing.
    repo.write("a.txt", "changed\n");
    repo.git(&["status"]);
    session.undo(id).unwrap();
    session.redo(id).unwrap();

    repo.git(&["add", "b.txt"]);
    assert!(
        session
            .undo(id)
            .unwrap_err()
            .to_string()
            .contains("changed outside gitgud")
    );
}

#[test]
fn respects_another_gits_index_lock() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "changed\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();
    let lock = repo.path().join(".git/index.lock");
    std::fs::write(&lock, "").unwrap();

    let err = session.undo(id).unwrap_err();

    assert!(err.to_string().contains("index.lock"), "{err}");
    assert!(lock.exists(), "someone else's lock is left alone");
    std::fs::remove_file(&lock).unwrap();
    session.undo(id).unwrap();
}

#[test]
fn a_lock_taken_during_undo_of_a_commit_moves_nothing() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "changed\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();
    session
        .write(id, "Commit", |r, g| r.commit(g, "commit a"))
        .unwrap();
    let tip = head(&repo);
    let lock = repo.path().join(".git/index.lock");
    std::fs::write(&lock, "").unwrap();

    assert!(session.undo(id).is_err());
    assert_eq!(head(&repo), tip, "the branch stays where the index is");
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(session.undo(id).unwrap().action, "Commit");
    assert_eq!(cached(&repo), "a.txt");
}

#[test]
fn a_failed_action_keeps_redo() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "changed\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();
    session.undo(id).unwrap();

    session
        .write(id, "Refused", |_, _| Err(Error::Refused("no".into())))
        .unwrap_err();

    assert_eq!(session.redo(id).unwrap().action, "Stage a.txt");
    assert_eq!(cached(&repo), "a.txt");
}

#[test]
fn a_failed_action_that_changed_something_can_be_undone() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "changed\n");
    session
        .write(id, "Stage then fail", |r, g| {
            r.stage(g, &paths(&["a.txt"]))?;
            Err(Error::Refused("stopped halfway".into()))
        })
        .unwrap_err();
    assert_eq!(cached(&repo), "a.txt");

    assert_eq!(session.undo(id).unwrap().action, "Stage then fail (failed)");
    assert_eq!(cached(&repo), "");
}

#[test]
fn a_repo_open_twice_still_writes_one_at_a_time() {
    let (repo, session, first) = setup();
    let second = session.open(repo.path()).unwrap().id;
    let (started, wait) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let order = std::sync::Mutex::new(Vec::new());
    let (session, order) = (&session, &order);

    std::thread::scope(|s| {
        s.spawn(move || {
            session
                .write(first, "slow", |_, _| {
                    started.send(()).unwrap();
                    released.recv().unwrap();
                    order.lock().unwrap().push("first");
                    Ok(())
                })
                .unwrap();
        });
        wait.recv().unwrap();
        let other = s.spawn(move || {
            session
                .write(second, "quick", |_, _| {
                    order.lock().unwrap().push("second");
                    Ok(())
                })
                .unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(150));
        release.send(()).unwrap();
        other.join().unwrap();
    });
    assert_eq!(*order.lock().unwrap(), ["first", "second"]);
}

#[test]
fn a_write_that_panics_doesnt_lock_the_repo_for_good() {
    let (repo, session, id) = setup();
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        session.write(id, "boom", |_, _| panic!("a bug"))
    }));
    assert!(panicked.is_err());
    repo.write("a.txt", "changed\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();
    assert_eq!(cached(&repo), "a.txt");
}

#[test]
fn the_log_survives_reopening_the_repo() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "changed\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &paths(&["a.txt"])))
        .unwrap();
    session.close(id).unwrap();

    let again = Session::default();
    let id2 = again.open(repo.path()).unwrap().id;
    assert_eq!(again.undo(id2).unwrap().action, "Stage a.txt");
}

#[test]
fn recording_an_entry_runs_no_git() {
    use gitgud_core::jobs::{self, JobKind, JobSpec, LogKind};

    let (repo, session, id) = setup();
    for i in 0..500 {
        repo.write(&format!("many/f{i}.txt"), "x");
    }
    repo.commit_all("many files");
    let open = session.get(id).unwrap();
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let oplog = gitgud_core::oplog::OpLog::for_repo(&open.repo);

    // Spec §6 wants an entry in ≤ 10 ms; one git process alone costs more on Windows.
    // Every git run is logged to the thread's job, so count those instead of timing.
    let job = session.jobs().add(JobSpec::new(JobKind::Write, "record"));
    {
        let _current = jobs::enter(job.handle());
        oplog.record(&open.repo, &git, "noop", || Ok(())).unwrap();
    }
    let ran: Vec<_> = session
        .jobs()
        .detail(job.id())
        .unwrap()
        .log
        .into_iter()
        .filter(|l| l.kind == LogKind::Command)
        .map(|l| l.text)
        .collect();
    job.finish(&Ok::<(), Error>(()));
    assert!(ran.is_empty(), "recording ran git: {ran:?}");
}

#[test]
fn unknown_repo_ids_fail() {
    let session = Session::default();
    assert!(matches!(session.undo(7), Err(Error::UnknownRepo(7))));
    assert!(matches!(session.redo(7), Err(Error::UnknownRepo(7))));
}

#[test]
fn prune_now_drops_expired_snapshots_and_keeps_active_ones_across_git_gc() {
    let repo = TestRepo::init();
    repo.write("a.txt", "base-a\n")
        .write("b.txt", "base-b\n")
        .commit_all("init");
    let r = gitgud_core::repo::open(repo.path()).unwrap();
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let log = gitgud_core::oplog::OpLog::for_repo(&r);

    repo.write("a.txt", "discarded-one-unique\n");
    log.record_destructive(&r, &git, "Discard a.txt", &paths(&["a.txt"]), || {
        repo.write("a.txt", "base-a\n");
        Ok(())
    })
    .unwrap();

    repo.write("b.txt", "discarded-two-unique\n");
    log.record_destructive(&r, &git, "Discard b.txt", &paths(&["b.txt"]), || {
        repo.write("b.txt", "base-b\n");
        Ok(())
    })
    .unwrap();

    let log_path = repo.path().join(".git/gitgud/oplog/log.json");
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&log_path).unwrap()).unwrap();
    let arr = raw.as_array_mut().unwrap();
    assert_eq!(arr.len(), 2);
    let old_tree = arr[0]["before"]["worktree"].as_str().unwrap().to_owned();
    let kept_tree = arr[1]["before"]["worktree"].as_str().unwrap().to_owned();
    assert_ne!(old_tree, kept_tree);

    let expired = arr[0]["time"].as_i64().unwrap() - 40 * 24 * 60 * 60;
    arr[0]["time"] = serde_json::json!(expired);
    std::fs::write(&log_path, serde_json::to_vec(&raw).unwrap()).unwrap();

    let stats = log.prune_now(&r, &git, 1, 30 * 24 * 60 * 60).unwrap();
    assert_eq!(stats.entry_count, 1);

    git.run(repo.path(), &["gc", "--prune=now"], None).unwrap();
    assert!(
        git.run(repo.path(), &["cat-file", "-e", &old_tree], None)
            .is_err(),
        "pruned snapshot tree should be collected by git gc"
    );
    git.run(repo.path(), &["cat-file", "-e", &kept_tree], None)
        .unwrap();

    let kept_id = log.entries().unwrap()[0].id;
    log.restore_entry_files(&r, &git, kept_id).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("b.txt")).unwrap(),
        "discarded-two-unique\n"
    );

    let mut raw2: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&log_path).unwrap()).unwrap();
    raw2[0]["time"] = serde_json::json!(expired);
    std::fs::write(&log_path, serde_json::to_vec(&raw2).unwrap()).unwrap();

    let empty_stats = log.prune_now(&r, &git, 0, 30 * 24 * 60 * 60).unwrap();
    assert_eq!(empty_stats.entry_count, 0);
    assert!(
        git.run(
            repo.path(),
            &[
                "show-ref",
                "--verify",
                "--quiet",
                gitgud_core::snapshot::SNAPSHOT_REF
            ],
            None,
        )
        .is_err(),
        "SNAPSHOT_REF should be deleted when zero entries remain"
    );
}

fn write_fake_lfs_object(git_dir: &std::path::Path, oid: &str, bytes: usize) {
    let dir = git_dir.join("lfs/objects").join(&oid[..2]).join(&oid[2..4]);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(oid), vec![0xabu8; bytes]).unwrap();
}

fn dir_files_bytes(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

#[test]
fn stats_counts_op_log_only_lfs_objects_and_reclaimable_preview() {
    let repo = TestRepo::init();
    let live_oid = "1".repeat(64);
    let prunable_oid = "2".repeat(64);
    let kept_oid = "3".repeat(64);
    let ptr = |oid: &str, len: usize| {
        format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {len}\n")
    };

    repo.write("live.png", &ptr(&live_oid, 4096))
        .commit_all("commit live lfs pointer");
    let git_dir = repo.path().join(".git");
    write_fake_lfs_object(&git_dir, &live_oid, 4096);
    write_fake_lfs_object(&git_dir, &prunable_oid, 10_000);
    write_fake_lfs_object(&git_dir, &kept_oid, 6_000);

    let r = gitgud_core::repo::open(repo.path()).unwrap();
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let log = gitgud_core::oplog::OpLog::for_repo(&r);

    repo.write("prunable.png", &ptr(&prunable_oid, 10_000));
    log.record_destructive(
        &r,
        &git,
        "Discard prunable.png",
        &paths(&["prunable.png"]),
        || {
            std::fs::remove_file(repo.path().join("prunable.png")).unwrap();
            Ok(())
        },
    )
    .unwrap();

    repo.write("kept.png", &ptr(&kept_oid, 6_000));
    log.record_destructive(&r, &git, "Discard kept.png", &paths(&["kept.png"]), || {
        std::fs::remove_file(repo.path().join("kept.png")).unwrap();
        Ok(())
    })
    .unwrap();

    let oplog_dir = git_dir.join("gitgud/oplog");
    let log_path = oplog_dir.join("log.json");
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&log_path).unwrap()).unwrap();
    let arr = raw.as_array_mut().unwrap();
    assert_eq!(arr.len(), 2);
    let expired = arr[0]["time"].as_i64().unwrap() - 40 * 24 * 60 * 60;
    arr[0]["time"] = serde_json::json!(expired);
    std::fs::write(&log_path, serde_json::to_vec(&raw).unwrap()).unwrap();

    let kept_indexes: std::collections::HashSet<&str> = ["before", "after"]
        .into_iter()
        .filter_map(|key| raw[1][key]["index"].as_str())
        .collect();
    let expected_entry0_index: u64 = ["before", "after"]
        .into_iter()
        .filter_map(|key| raw[0][key]["index"].as_str())
        .filter(|name| !kept_indexes.contains(name))
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .filter_map(|name| std::fs::metadata(oplog_dir.join(name)).ok())
        .map(|m| m.len())
        .sum();
    let oplog_dir_bytes = dir_files_bytes(&oplog_dir);

    let stats = log.stats_with_limits(&r, 1, 30 * 24 * 60 * 60).unwrap();
    assert_eq!(stats.entry_count, 2);
    assert_eq!(stats.prunable_count, 1);
    assert_eq!(stats.total_bytes, oplog_dir_bytes + 10_000 + 6_000);
    assert_eq!(stats.reclaimable_bytes, expected_entry0_index + 10_000);

    let pruned = log.prune_now(&r, &git, 1, 30 * 24 * 60 * 60).unwrap();
    let oplog_dir_after = dir_files_bytes(&oplog_dir);
    assert_eq!(pruned.entry_count, 1);
    assert_eq!(pruned.prunable_count, 0);
    assert_eq!(pruned.reclaimable_bytes, 0);
    assert_eq!(pruned.total_bytes, oplog_dir_after + 6_000);

    // The walk's answer is kept, and a commit that reaches the object retires it.
    assert_eq!(log.stats(&r).unwrap().total_bytes, oplog_dir_after + 6_000);
    repo.write("kept.png", &ptr(&kept_oid, 6_000))
        .commit_all("commit kept pointer");
    assert_eq!(
        log.stats(&r).unwrap().total_bytes,
        dir_files_bytes(&oplog_dir)
    );
}

#[test]
fn outside_reflog_keeps_gitgud_mentions_in_user_commits_and_non_utf8_rebase_files_roundtrip() {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n").commit_all("add gitgud support");
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let r = gitgud_core::repo::open(repo.path()).unwrap();

    let entries = r.outside_reflog(&git, 10).unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e.action.contains("add gitgud support")),
        "{entries:?}"
    );
    assert!(entries[0].time > 0);

    // Simulate non-UTF-8 rebase-merge file across record + undo + redo.
    let log = gitgud_core::oplog::OpLog::for_repo(&r);
    let rebase_dir = repo.path().join(".git/rebase-merge");
    std::fs::create_dir_all(&rebase_dir).unwrap();
    std::fs::write(rebase_dir.join("msg"), [0xffu8, 0xfe, b'x']).unwrap();
    log.record(&r, &git, "Finish rebase", || {
        std::fs::remove_dir_all(&rebase_dir).unwrap();
        Ok(())
    })
    .unwrap();
    assert!(!rebase_dir.exists());

    log.undo(&r, &git).unwrap();
    assert_eq!(
        std::fs::read(rebase_dir.join("msg")).unwrap(),
        [0xffu8, 0xfe, b'x']
    );
    log.redo(&r, &git).unwrap();
    assert!(!rebase_dir.exists());
}

#[test]
fn scoped_snapshots_reuse_clean_head_tree_and_capture_dirty_modifications_untracked_and_deletions()
{
    let repo = TestRepo::init();
    repo.write("clean.txt", "clean\n")
        .write("mod.txt", "v1\n")
        .write("del.txt", "bye\n")
        .commit_all("base");
    let head_tree = repo.git(&["rev-parse", "HEAD^{tree}"]).trim().to_owned();

    let r = gitgud_core::repo::open(repo.path()).unwrap();
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let log = gitgud_core::oplog::OpLog::for_repo(&r);

    // Clean destructive op reuses HEAD^{tree} directly (before & after).
    log.record_destructive(&r, &git, "Clean pull", &paths(&["clean.txt"]), || Ok(()))
        .unwrap();

    // Dirty destructive op with modified, untracked, and deleted files in `paths`.
    repo.write("mod.txt", "dirty\n")
        .write("extra.txt", "untracked\n");
    std::fs::remove_file(repo.path().join("del.txt")).unwrap();
    log.record_destructive(
        &r,
        &git,
        "Discard mix",
        &paths(&["mod.txt", "extra.txt", "del.txt"]),
        || {
            repo.write("mod.txt", "v1\n").write("del.txt", "bye\n");
            let _ = std::fs::remove_file(repo.path().join("extra.txt"));
            Ok(())
        },
    )
    .unwrap();

    let raw: serde_json::Value = serde_json::from_slice(
        &std::fs::read(repo.path().join(".git/gitgud/oplog/log.json")).unwrap(),
    )
    .unwrap();
    let arr = raw.as_array().unwrap();
    assert_eq!(
        arr[0]["before"]["worktree"].as_str(),
        Some(head_tree.as_str())
    );
    assert_eq!(
        arr[0]["after"]["worktree"].as_str(),
        Some(head_tree.as_str())
    );
    assert_ne!(
        arr[1]["before"]["worktree"].as_str(),
        Some(head_tree.as_str())
    );
    assert_eq!(
        arr[1]["after"]["worktree"].as_str(),
        Some(head_tree.as_str())
    );

    // Undo puts modified + untracked + deleted back exactly as captured.
    log.undo(&r, &git).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("mod.txt")).unwrap(),
        "dirty\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.path().join("extra.txt")).unwrap(),
        "untracked\n"
    );
    assert!(!repo.path().join("del.txt").exists());

    // Redo discards them again, and restore_entry_files brings back the captured state too.
    log.redo(&r, &git).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("mod.txt")).unwrap(),
        "v1\n"
    );
    assert!(!repo.path().join("extra.txt").exists());
    assert_eq!(
        std::fs::read_to_string(repo.path().join("del.txt")).unwrap(),
        "bye\n"
    );

    let entry_id = log.entries().unwrap()[1].id;
    log.restore_entry_files(&r, &git, entry_id).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("mod.txt")).unwrap(),
        "dirty\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.path().join("extra.txt")).unwrap(),
        "untracked\n"
    );
    assert!(!repo.path().join("del.txt").exists());
}

#[test]
fn deduplicates_identical_oplog_index_files_and_refcounts_on_prune() {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n").commit_all("init");
    let r = gitgud_core::repo::open(repo.path()).unwrap();
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let log = gitgud_core::oplog::OpLog::for_repo(&r);
    let oplog_dir = repo.path().join(".git/gitgud/oplog");

    // Two no-op index ops share one copy instead of four duplicates.
    log.record(&r, &git, "First noop", || Ok(())).unwrap();
    log.record(&r, &git, "Second noop", || Ok(())).unwrap();
    let shared_idx = index_copies(&oplog_dir);
    assert_eq!(shared_idx.len(), 1, "{shared_idx:?}");
    assert!(shared_idx[0].starts_with("idx-"), "{shared_idx:?}");

    // Third op changes `.git/index` so it owns a distinct `after` index file.
    repo.write("b.txt", "new\n");
    log.record(&r, &git, "Stage b.txt", || {
        r.stage(&git, &paths(&["b.txt"]))
    })
    .unwrap();
    assert_eq!(index_copies(&oplog_dir).len(), 2);

    // Expire the first entry only: shared index stays because entry 2 & 3 still reference it.
    let log_path = oplog_dir.join("log.json");
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&log_path).unwrap()).unwrap();
    let expired = raw[0]["time"].as_i64().unwrap() - 40 * 24 * 60 * 60;
    raw[0]["time"] = serde_json::json!(expired);
    std::fs::write(&log_path, serde_json::to_vec(&raw).unwrap()).unwrap();

    log.prune_now(&r, &git, 2, 30 * 24 * 60 * 60).unwrap();
    assert!(oplog_dir.join(&shared_idx[0]).exists());

    // Prune everything: both deduplicated index files are removed.
    let mut raw2: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&log_path).unwrap()).unwrap();
    for item in raw2.as_array_mut().unwrap() {
        item["time"] = serde_json::json!(expired);
    }
    std::fs::write(&log_path, serde_json::to_vec(&raw2).unwrap()).unwrap();
    log.prune_now(&r, &git, 0, 30 * 24 * 60 * 60).unwrap();
    let remaining = index_copies(&oplog_dir);
    assert!(remaining.is_empty(), "{remaining:?}");
}

/// On branch `other`, whose `a.txt` and `b.txt` differ from `main`'s.
fn switched() -> (TestRepo, Session, u32) {
    let (repo, session, id) = setup();
    repo.write("b.txt", "main").commit_all("b");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("a.txt", "other")
        .write("b.txt", "other")
        .commit_all("other");
    repo.git(&["checkout", "-q", "main"]);
    session.refresh(id).unwrap();
    session.checkout(id, "other").unwrap();
    (repo, session, id)
}

fn read(repo: &TestRepo, path: &str) -> String {
    std::fs::read_to_string(repo.path().join(path)).unwrap()
}

#[cfg(windows)]
#[test]
fn an_undo_over_a_file_another_program_holds_moves_nothing_and_names_it() {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ_WRITE: u32 = 3;

    let (repo, session, id) = switched();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ_WRITE)
        .open(repo.path().join("b.txt"))
        .unwrap();

    let err = session.undo(id).unwrap_err().to_string();

    assert!(err.contains("b.txt"), "{err}");
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "other");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    assert_eq!(read(&repo, "a.txt"), "other");

    drop(held);
    session.undo(id).unwrap();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "main");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    assert_eq!(read(&repo, "b.txt"), "main");
}

#[test]
fn an_undo_whose_files_fail_to_come_back_can_be_retried() {
    let (repo, session, id) = setup();
    repo.git(&["config", "filter.x.clean", "cat"]);
    repo.git(&["config", "filter.x.smudge", "cat"]);
    repo.git(&["config", "filter.x.required", "true"]);
    repo.write(".gitattributes", "*.dat filter=x\n")
        .write("a.txt", "main")
        .write("c.dat", "main")
        .commit_all("filtered");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("a.txt", "other").commit_all("other");
    repo.git(&["rm", "-q", "c.dat"]);
    repo.commit_all("no c.dat");
    repo.git(&["checkout", "-q", "main"]);
    session.refresh(id).unwrap();
    session.checkout(id, "other").unwrap();

    repo.git(&["config", "filter.x.smudge", "false"]);
    session.undo(id).unwrap_err();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "other");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    assert_eq!(read(&repo, "a.txt"), "other");

    repo.git(&["config", "filter.x.smudge", "cat"]);
    session.undo(id).unwrap();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "main");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    assert_eq!(read(&repo, "c.dat"), "main");
}

#[test]
fn an_undo_that_can_go_neither_way_is_not_stuck() {
    let (repo, session, id) = setup();
    repo.git(&["config", "filter.x.clean", "cat"]);
    repo.git(&["config", "filter.x.smudge", "cat"]);
    repo.git(&["config", "filter.x.required", "true"]);
    repo.write(".gitattributes", "*.dat filter=x\n")
        .write("c.dat", "main")
        .commit_all("filtered");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("c.dat", "other").commit_all("other");
    repo.git(&["checkout", "-q", "main"]);
    session.refresh(id).unwrap();
    session.checkout(id, "other").unwrap();

    repo.git(&["config", "filter.x.smudge", "false"]);
    let err = session.undo(id).unwrap_err().to_string();
    assert!(err.contains("couldn't be put back"), "{err}");

    // Whichever side it ended on, the op log agrees with the repo.
    repo.git(&["config", "filter.x.smudge", "cat"]);
    repo.git(&["checkout", "-q", "--", "."]);
    let undone = session.op_log(id).unwrap()[0].undone;
    let branch = repo.git(&["branch", "--show-current"]);
    assert_eq!(branch.trim(), if undone { "main" } else { "other" });
    if undone {
        session.redo(id).unwrap();
    } else {
        session.undo(id).unwrap();
    }
}

fn read_log(repo: &TestRepo) -> serde_json::Value {
    let log = repo.path().join(".git/gitgud/oplog/log.json");
    serde_json::from_slice(&std::fs::read(log).unwrap()).unwrap()
}

/// Rewrites the op log as 0.9 kept it: raw index copies, paths inside `log.json`.
fn as_written_by_0_9(repo: &TestRepo) {
    let dir = repo.path().join(".git/gitgud/oplog");
    let unpack = |name: &str| zstd::decode_all(&*std::fs::read(dir.join(name)).unwrap()).unwrap();
    let mut log = read_log(repo);
    for entry in log.as_array_mut().unwrap() {
        let paths = format!("paths-{}-{}.json.zst", entry["id"], entry["time"]);
        if dir.join(&paths).exists() {
            entry["paths"] = serde_json::from_slice(&unpack(&paths)).unwrap();
            std::fs::remove_file(dir.join(&paths)).unwrap();
        }
        for side in ["before", "after"] {
            let packed = entry[side]["index"].as_str().unwrap().to_owned();
            let raw = packed.strip_suffix(".zst").unwrap();
            std::fs::write(dir.join(raw), unpack(&packed)).unwrap();
            entry[side]["index"] = raw.into();
        }
    }
    for name in index_copies(&dir) {
        if name.ends_with(".zst") {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
    }
    std::fs::write(dir.join("log.json"), log.to_string()).unwrap();
}

#[test]
fn a_log_written_by_0_9_opens_undoes_and_shrinks_on_the_first_write() {
    let (repo, session, id) = switched();
    session.discard(id, &paths(&["a.txt"])).unwrap();
    as_written_by_0_9(&repo);
    let oplog = repo.path().join(".git/gitgud/oplog");
    assert!(index_copies(&oplog).iter().all(|n| n.ends_with(".index")));

    let listed = session.op_log(id).unwrap();
    assert_eq!(listed[0].paths, ["a.txt"]);
    assert_eq!(listed[1].paths, ["a.txt", "b.txt"]);

    session.undo(id).unwrap();
    session.undo(id).unwrap();

    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "main");
    assert_eq!(read(&repo, "b.txt"), "main");
    assert!(index_copies(&oplog).iter().all(|n| n.ends_with(".zst")));
    assert_eq!(session.op_log(id).unwrap()[1].paths, ["a.txt", "b.txt"]);
    session.redo(id).unwrap();
    assert_eq!(read(&repo, "b.txt"), "other");
}

#[test]
fn an_action_on_many_files_adds_little_to_the_log_itself() {
    let (repo, session, id) = setup();
    let files: Vec<String> = (0..500)
        .map(|i| format!("Assets/Deep/Folder/file-{i}.txt"))
        .collect();
    for file in &files {
        repo.write(file, "base");
    }
    repo.commit_all("files");
    for file in &files {
        repo.write(file, "edited");
    }

    session.discard(id, &files).unwrap();

    assert!(read_log(&repo).to_string().len() < 3_000);
    assert_eq!(session.op_log(id).unwrap()[0].paths, files);
    session.undo(id).unwrap();
    assert_eq!(read(&repo, &files[499]), "edited");
}

// 0.9 reads the index copy before it moves anything. If it could, it would undo an
// action whose file list it can't see, and leave the files behind.
#[test]
fn version_0_9_can_not_undo_an_entry_whose_files_it_can_not_see() {
    let (repo, _session, _id) = switched();
    let oplog = repo.path().join(".git/gitgud/oplog");
    for entry in read_log(&repo).as_array().unwrap() {
        assert!(entry["paths"].as_array().unwrap().is_empty());
        for side in ["before", "after"] {
            let copy = oplog.join(entry[side]["index"].as_str().unwrap());
            let read =
                gix::index::File::at(&copy, gix::hash::Kind::Sha1, false, Default::default());
            assert!(read.is_err(), "{}", copy.display());
        }
    }
}

#[test]
fn a_missing_file_list_refuses_the_undo_and_moves_nothing() {
    let (repo, session, id) = switched();
    let entry = &read_log(&repo)[0];
    let list = format!("paths-{}-{}.json.zst", entry["id"], entry["time"]);
    std::fs::remove_file(repo.path().join(".git/gitgud/oplog").join(&list)).unwrap();

    let err = session.undo(id).unwrap_err().to_string();

    assert!(err.contains(&list), "{err}");
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "other");
    assert_eq!(session.op_log(id).unwrap().len(), 1);
}
