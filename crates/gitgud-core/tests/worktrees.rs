use std::fs;
use std::path::PathBuf;

use gitgud_core::session::Session;
use gitgud_core::testing::TestRepo;

#[test]
fn lists_linked_worktree_proposes_from_it_and_approves_onto_main() {
    let main = TestRepo::init();
    main.write("app.txt", "v1\n").commit_all("initial");

    let wt_parent = tempfile::tempdir().unwrap();
    let wt_dir: PathBuf = wt_parent.path().join("agent-wt");
    main.git(&[
        "worktree",
        "add",
        "-b",
        "agent/feature",
        wt_dir.to_str().unwrap(),
    ]);
    fs::write(wt_dir.join("app.txt"), "v2 from worktree\n").unwrap();

    let session = Session::default();
    let opened = session.open(main.path()).unwrap();

    let worktrees = session.worktrees_list(opened.id).unwrap();
    let linked = worktrees.iter().find(|w| !w.is_main).unwrap();
    assert_eq!(linked.branch.as_deref(), Some("agent/feature"));
    assert_eq!(linked.dirty_count, 1);

    let prop = session
        .propose_from_worktree(
            opened.id,
            &wt_dir,
            "feat: import worktree edits",
            Some("tested in linked worktree"),
            Some("worktree-agent"),
        )
        .unwrap();
    assert_eq!(prop.files, vec!["app.txt"]);

    let listed = session.proposals_list(opened.id).unwrap().proposals;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, prop.id);

    session
        .proposal_approve(opened.id, &prop.id, None, &[])
        .unwrap();
    assert_eq!(
        fs::read_to_string(main.path().join("app.txt")).unwrap(),
        "v2 from worktree\n"
    );

    main.git(&["worktree", "remove", "--force", wt_dir.to_str().unwrap()]);
}

/// The temp folder can be a short path (`RUNNER~1`), which git spells out.
fn resolved(path: &str) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.into())
}

/// `(path, branch, head)` of each block of `git worktree list --porcelain`.
fn cli_worktrees(repo: &TestRepo) -> Vec<(PathBuf, Option<String>, String)> {
    let out = repo.git(&["worktree", "list", "--porcelain"]);
    out.trim()
        .split("\n\n")
        .map(|block| {
            let field = |name: &str| {
                block
                    .lines()
                    .find_map(|l| l.strip_prefix(name))
                    .map(str::to_owned)
            };
            (
                resolved(&field("worktree ").unwrap()),
                field("branch refs/heads/"),
                field("HEAD ").unwrap(),
            )
        })
        .collect()
}

#[test]
fn lists_worktrees_as_git_does_without_running_it() {
    use gitgud_core::jobs::{JobKind, JobSpec, Jobs, enter};
    let main = TestRepo::init();
    main.write("app.txt", "v1\n").commit_all("initial");
    let parent = tempfile::tempdir().unwrap();
    let at = |name: &str| parent.path().join(name).to_str().unwrap().to_owned();
    main.git(&["worktree", "add", "-q", "-b", "agent/b", &at("b")]);
    main.git(&["worktree", "add", "-q", "--detach", &at("a")]);
    main.git(&["worktree", "add", "-q", "-b", "gone", &at("gone")]);
    fs::remove_dir_all(at("gone")).unwrap();
    main.write("app.txt", "v2\n").commit_all("second");
    main.write("app.txt", "v3\n").write("new.txt", "new\n");

    let session = Session::default();
    for (open_at, dirty) in [(main.path().to_path_buf(), 2), (at("b").into(), 0)] {
        let id = session.open(&open_at).unwrap().id;
        let jobs = Jobs::default();
        let job = jobs.start(JobSpec::new(JobKind::Write, "worktrees"));
        let listed = {
            let _current = enter(job.handle());
            session.worktrees_list(id).unwrap()
        };
        let log = jobs.detail(job.id()).unwrap().log;
        assert!(log.is_empty(), "{log:?}");
        let mut got: Vec<_> = listed
            .iter()
            .map(|w| (resolved(&w.path), w.branch.clone(), w.head.clone()))
            .collect();
        let mut want = cli_worktrees(&main);
        assert_eq!(got[0], want[0], "the main one first");
        got.sort();
        want.sort();
        assert_eq!(got, want);
        let here: Vec<_> = listed.iter().filter(|w| w.is_main).collect();
        assert_eq!(here.len(), 1);
        assert_eq!(here[0].dirty_count, dirty);
        assert_eq!(listed[0].dirty_count, 2);
    }
}

#[test]
fn propose_from_worktree_refuses_unrelated_repo_without_writing_into_it() {
    let main = TestRepo::init();
    main.write("a.txt", "a\n").commit_all("init");
    let unrelated = TestRepo::init();
    unrelated.write("b.txt", "b\n").commit_all("init");
    unrelated.write("b.txt", "dirty\n");

    let session = Session::default();
    let opened = session.open(main.path()).unwrap();
    let err = session
        .propose_from_worktree(opened.id, unrelated.path(), "cross repo", None, None)
        .unwrap_err();
    assert!(
        matches!(err, gitgud_core::repo::Error::Refused(_)),
        "{err:?}"
    );
    assert!(
        !unrelated.path().join(".git/gitgud/proposals").exists(),
        "unrelated repo must not be mutated on refusal"
    );
}

#[test]
fn tracks_stale_origin_commits_refreshes_index_and_records_timings() {
    let remote = TestRepo::init();
    remote.write("f.txt", "base\n").commit_all("base");
    remote.git(&["branch", "-M", "main"]);
    let bare = tempfile::tempdir().unwrap();
    let bare_path = bare.path().to_str().unwrap();
    remote.git(&[
        "clone",
        "--bare",
        remote.path().to_str().unwrap(),
        bare_path,
    ]);

    let work = TestRepo::init();
    work.git(&["remote", "add", "origin", bare_path]);
    work.git(&["fetch", "origin"]);
    work.git(&["checkout", "-B", "main", "origin/main"]);
    work.git(&["branch", "--set-upstream-to=origin/main", "main"]);
    work.write("f.txt", "pushed\n").commit_all("pushed work");
    work.git(&["push", "origin", "main"]);
    let old_oid = work.git(&["rev-parse", "HEAD"]).trim().to_owned();

    // Rewrite locally (reset back + new commit) so old_oid remains only on origin/main.
    work.git(&["reset", "--hard", "HEAD~1"]);
    work.write("f.txt", "rewritten\n")
        .commit_all("rewritten work");

    let session = Session::default();
    let opened = session.open(work.path()).unwrap();
    session.repo_status(opened.id).unwrap();
    session.graph_rows(opened.id, 0, 10).unwrap();
    session.refresh_index(opened.id).unwrap();

    let stale = session
        .stale_origin_commits(opened.id, "origin/main")
        .unwrap();
    assert_eq!(stale, vec![old_oid]);

    let timings = session.recent_timings();
    assert!(timings.iter().any(|t| t.op == "open"));
    assert!(timings.iter().any(|t| t.op == "status"));
    assert!(timings.iter().any(|t| t.op == "graph_rows"));
    assert!(timings.iter().any(|t| t.op == "refresh_index"));
}

/// Snapshots of every worktree hang on one shared ref: pruning in one must keep the others'.
#[test]
fn pruning_in_a_linked_worktree_keeps_the_main_checkouts_undo() {
    let main = TestRepo::init();
    main.write("a.txt", "base\n").commit_all("init");
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let r = gitgud_core::repo::open(main.path()).unwrap();
    let log = gitgud_core::oplog::OpLog::for_repo(&r);
    main.write("a.txt", "precious\n");
    log.record_destructive(&r, &git, "Discard a.txt", &["a.txt".to_owned()], || {
        main.write("a.txt", "base\n");
        Ok(())
    })
    .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let linked = dir.path().join("linked");
    main.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "side",
        linked.to_str().unwrap(),
    ]);
    let l = gitgud_core::repo::open(&linked).unwrap();
    gitgud_core::oplog::OpLog::for_repo(&l)
        .prune_now(&l, &git, 0, 0)
        .unwrap();
    main.git(&["gc", "-q", "--prune=now"]);

    let id = log.entries().unwrap()[0].id;
    log.restore_entry_files(&r, &git, id).unwrap();
    assert_eq!(
        std::fs::read_to_string(main.path().join("a.txt")).unwrap(),
        "precious\n"
    );
}

#[test]
fn the_lfs_objects_a_linked_worktree_can_undo_to_are_known_from_the_main_checkout() {
    let main = TestRepo::init();
    main.write("a.bin", "a\n").commit_all("init");
    let dir = tempfile::tempdir().unwrap();
    let linked = dir.path().join("linked");
    let folder = linked.to_str().unwrap();
    main.git(&["worktree", "add", "-q", "-b", "side", folder]);
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let l = gitgud_core::repo::open(&linked).unwrap();

    let oid = "ab".repeat(32);
    let pointer =
        format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize 12\n");
    fs::write(linked.join("a.bin"), pointer).unwrap();
    let paths = ["a.bin".to_owned()];
    gitgud_core::oplog::OpLog::for_repo(&l)
        .record_destructive(&l, &git, "Discard", &paths, || l.discard(&git, &paths))
        .unwrap();

    let m = gitgud_core::repo::open(main.path()).unwrap();
    let needed = gitgud_core::oplog::OpLog::for_repo(&m)
        .lfs_oids(&m)
        .unwrap();
    assert!(needed.contains(&oid), "{needed:?}");
}

// Before each worktree had a ref of its own, all snapshots hung on the shared one.
#[test]
fn pruning_the_main_checkout_keeps_what_an_older_gitgud_pinned_for_a_linked_worktree() {
    let main = TestRepo::init();
    main.write("a.txt", "a\n")
        .write("b.txt", "b\n")
        .commit_all("init");
    let dir = tempfile::tempdir().unwrap();
    let linked = dir.path().join("linked");
    let folder = linked.to_str().unwrap();
    main.git(&["worktree", "add", "-q", "-b", "side", folder]);
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let l = gitgud_core::repo::open(&linked).unwrap();
    let log = gitgud_core::oplog::OpLog::for_repo(&l);
    let discard = |path: &str| {
        fs::write(linked.join(path), "precious\n").unwrap();
        let paths = [path.to_owned()];
        log.record_destructive(&l, &git, "Discard", &paths, || l.discard(&git, &paths))
            .unwrap();
    };

    discard("a.txt");
    let own_ref = gitgud_core::snapshot::snapshot_ref(&l);
    let tip = main.git(&["rev-parse", &own_ref]);
    main.git(&["update-ref", "refs/gitgud/snapshots", tip.trim()]);
    main.git(&["update-ref", "-d", &own_ref]);
    discard("b.txt");

    let m = gitgud_core::repo::open(main.path()).unwrap();
    gitgud_core::oplog::OpLog::for_repo(&m)
        .prune_now(&m, &git, 0, 0)
        .unwrap();
    main.git(&["gc", "-q", "--prune=now"]);

    log.undo(&l, &git).unwrap();
    log.undo(&l, &git).unwrap();
    for path in ["a.txt", "b.txt"] {
        let text = fs::read_to_string(linked.join(path)).unwrap();
        assert_eq!(text, "precious\n", "{path}");
    }
}
