//! What an action overwrites, Ctrl+Z brings back.

use gitgud_core::oplog::OpLog;
use gitgud_core::ops::ResetMode;
use gitgud_core::rebase::RebaseStep;
use gitgud_core::sequencer::SequencerStep;
use gitgud_core::session::Session;
use gitgud_core::testing::{TestRepo, head, read, rev};

const LINES: &str = "1\n2\n3\n4\n5\n6\n7\n8\n";

fn open(repo: &TestRepo) -> (Session, u32) {
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    (session, id)
}

fn discard(session: &Session, id: u32, path: &str) {
    let paths = [path.to_owned()];
    session
        .write_destructive(id, "Discard", &paths, |r, g| r.discard(g, &paths))
        .unwrap();
}

/// `main` and `other` clash on a.txt; notes.txt is in neither change.
fn clashing() -> (TestRepo, Session, u32) {
    let repo = TestRepo::init();
    repo.write("a.txt", "base\n")
        .write("notes.txt", "committed\n")
        .commit_all("base");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("a.txt", "theirs\n").commit_all("theirs");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "yours\n").commit_all("yours");
    let (session, id) = open(&repo);
    (repo, session, id)
}

/// Edits notes.txt, runs `abort`, and expects undo to bring the edit back.
fn keeps_an_edit_through(
    (repo, session, id): &(TestRepo, Session, u32),
    abort: impl FnOnce(&Session, u32),
) {
    repo.write("notes.txt", "edited meanwhile\n");
    abort(session, *id);
    session.undo(*id).unwrap();
    assert_eq!(read(repo, "notes.txt").unwrap(), "edited meanwhile\n");
}

#[test]
fn aborting_a_merge_keeps_edits_to_other_files_for_undo() {
    let at = clashing();
    at.1.merge(at.2, "other").unwrap();
    keeps_an_edit_through(&at, |s, id| drop(s.merge_abort(id).unwrap()));
}

#[test]
fn undoing_a_conflicted_merge_keeps_edits_git_would_autostash() {
    let (repo, session, id) = clashing();
    repo.git(&["config", "merge.autoStash", "true"]);
    repo.write("notes.txt", "my edit\n");
    session.merge(id, "other").unwrap();
    session.undo(id).unwrap();
    assert_eq!(read(&repo, "notes.txt").unwrap(), "my edit\n");
    assert_eq!(repo.git(&["stash", "list"]), "");
}

#[test]
fn aborting_or_skipping_in_a_rebase_keeps_edits_to_other_files_for_undo() {
    for step in [RebaseStep::Abort, RebaseStep::Skip] {
        let at = clashing();
        at.1.rebase(at.2, "other").unwrap();
        keeps_an_edit_through(&at, |s, id| drop(s.rebase_step(id, step).unwrap()));
    }
}

#[test]
fn aborting_a_cherry_pick_keeps_edits_to_other_files_for_undo() {
    let at = clashing();
    at.1.cherry_pick(at.2, &rev(&at.0, "other")).unwrap();
    keeps_an_edit_through(&at, |s, id| {
        drop(s.sequencer_step(id, SequencerStep::Abort).unwrap());
    });
}

#[test]
fn undoes_a_discard_of_a_file_committed_with_crlf_under_autocrlf() {
    let repo = TestRepo::init();
    repo.write("a.txt", "one\r\n").commit_all("init");
    repo.git(&["config", "core.autocrlf", "true"]);
    let (session, id) = open(&repo);
    repo.write("a.txt", "one\r\ntwo\r\n");
    discard(&session, id, "a.txt");
    assert_eq!(read(&repo, "a.txt").unwrap(), "one\r\n");

    session.undo(id).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "one\r\ntwo\r\n");
    session.redo(id).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "one\r\n");
}

#[test]
fn undoes_a_checkout_that_only_changes_a_file_names_case() {
    let repo = TestRepo::init();
    repo.write("Name.txt", "old\n").commit_all("init");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.git(&["mv", "Name.txt", "name.txt"]);
    repo.write("name.txt", "new\n").commit_all("rename");
    repo.git(&["checkout", "-q", "main"]);
    let (session, id) = open(&repo);

    session.checkout(id, "other").unwrap();
    session.undo(id).unwrap();
    assert_eq!(read(&repo, "Name.txt").unwrap(), "old\n");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn a_whole_tree_snapshot_keeps_tracked_files_a_gitignore_matches() {
    let repo = TestRepo::init();
    repo.write(".gitignore", "*.log\n")
        .write("kept.log", "committed\n");
    repo.git(&["add", "-f", "kept.log"]);
    let files: Vec<String> = (0..501).map(|i| format!("many/{i}.txt")).collect();
    for file in &files {
        repo.write(file, "a\n");
    }
    repo.commit_all("init");
    let (session, id) = open(&repo);
    for file in &files {
        repo.write(file, "edited\n");
    }
    repo.write("kept.log", "edited\n");
    let mut paths = files.clone();
    paths.push("kept.log".into());

    session
        .write_destructive(id, "Discard", &paths, |r, g| r.discard(g, &paths))
        .unwrap();
    assert_eq!(read(&repo, "kept.log").unwrap(), "committed\n");
    session.undo(id).unwrap();
    assert_eq!(read(&repo, "kept.log").unwrap(), "edited\n");
    assert_eq!(read(&repo, "many/500.txt").unwrap(), "edited\n");
}

#[test]
fn a_checkout_over_an_ignored_file_brings_it_back_on_undo() {
    let repo = TestRepo::init();
    repo.write(".gitignore", "local.cfg\n").commit_all("init");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("local.cfg", "from other\n");
    repo.git(&["add", "-f", "local.cfg"]);
    repo.git(&["commit", "-q", "-m", "track it"]);
    repo.git(&["checkout", "-q", "main"]);
    repo.write("local.cfg", "mine\n");
    let (session, id) = open(&repo);

    session.checkout(id, "other").unwrap();
    assert_eq!(read(&repo, "local.cfg").unwrap(), "from other\n");
    session.undo(id).unwrap();
    assert_eq!(read(&repo, "local.cfg").unwrap(), "mine\n");
    session.redo(id).unwrap();
    assert_eq!(read(&repo, "local.cfg").unwrap(), "from other\n");
}

/// `main` moved old/a.txt to new/a.txt; `other` edited it in place and added old/b.txt.
fn renamed_here_edited_there() -> (TestRepo, Session, u32) {
    let repo = TestRepo::init();
    repo.write("old/a.txt", LINES).commit_all("base");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("old/a.txt", &LINES.replace('8', "eight"))
        .write("old/b.txt", "added\n")
        .commit_all("edit");
    repo.git(&["checkout", "-q", "main"]);
    std::fs::create_dir(repo.path().join("new")).unwrap();
    repo.git(&["mv", "old/a.txt", "new/a.txt"]);
    repo.commit_all("move");
    let (session, id) = open(&repo);
    (repo, session, id)
}

#[test]
fn undoing_a_merge_a_pick_or_a_rebase_cleans_the_files_it_followed_through_a_rename() {
    type Run = fn(&Session, u32, &str);
    let runs: [Run; 3] = [
        |s, id, _| drop(s.merge(id, "other").unwrap()),
        |s, id, tip| drop(s.cherry_pick(id, tip).unwrap()),
        |s, id, _| drop(s.rebase(id, "other").unwrap()),
    ];
    for run in runs {
        let (repo, session, id) = renamed_here_edited_there();
        let before = head(&repo);
        run(&session, id, &rev(&repo, "other"));
        assert!(read(&repo, "new/a.txt").unwrap().contains("eight"));

        session.undo(id).unwrap();
        assert_eq!(head(&repo), before);
        assert_eq!(read(&repo, "new/a.txt").unwrap(), LINES);
        assert_eq!(repo.git(&["status", "--porcelain"]), "");
    }
}

#[test]
fn an_action_on_no_files_does_not_store_the_work_tree() {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n").commit_all("init");
    repo.write("a.txt", "2\n");
    let (session, id) = open(&repo);
    session
        .write_destructive(id, "Nothing", &[], |_, _| Ok(()))
        .unwrap();
    assert_eq!(
        rev(&repo, "refs/gitgud/snapshots^{tree}"),
        rev(&repo, "HEAD^{tree}")
    );
}

fn upstream(repo: &TestRepo, branch: &str) -> String {
    let format = "--format=%(upstream)";
    repo.git(&["for-each-ref", format, &format!("refs/heads/{branch}")])
        .trim()
        .to_owned()
}

/// `feature` tracks origin/feature.
fn tracking() -> (TestRepo, Session, u32) {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n").commit_all("init");
    repo.git(&["branch", "feature"]);
    repo.git(&["remote", "add", "origin", "https://example.invalid/r.git"]);
    repo.git(&["update-ref", "refs/remotes/origin/feature", "main"]);
    repo.git(&["branch", "-q", "-u", "origin/feature", "feature"]);
    let (session, id) = open(&repo);
    (repo, session, id)
}

#[test]
fn undoing_a_branch_delete_or_rename_brings_its_upstream_back() {
    let (repo, session, id) = tracking();
    let expected = "refs/remotes/origin/feature";

    session.delete_branch(id, "feature", true).unwrap();
    session.undo(id).unwrap();
    assert_eq!(upstream(&repo, "feature"), expected);

    session.rename_branch(id, "feature", "renamed").unwrap();
    assert_eq!(upstream(&repo, "renamed"), expected);
    session.undo(id).unwrap();
    assert_eq!(upstream(&repo, "feature"), expected);
    assert!(!repo.git_ok(&["config", "--get-regexp", "^branch[.]renamed[.]"]));
    session.redo(id).unwrap();
    assert_eq!(upstream(&repo, "renamed"), expected);
}

#[test]
fn undoes_a_rename_into_a_folder_of_the_same_name_and_back() {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n").commit_all("init");
    repo.git(&["checkout", "-q", "-b", "feature"]);
    let (session, id) = open(&repo);

    // git itself needs the detour: `feature` can't become `feature/x` in one go.
    session
        .write(id, "Rename feature to feature/x", |r, g| {
            r.rename_branch(g, "feature", "tmp")?;
            r.rename_branch(g, "tmp", "feature/x")
        })
        .unwrap();
    session.undo(id).unwrap();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "feature");
    session.redo(id).unwrap();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "feature/x");
}

#[test]
fn undoing_a_reset_puts_a_file_back_where_a_folder_took_its_place() {
    let repo = TestRepo::init();
    repo.write("foo/deep/x.txt", "x\n").commit_all("folder");
    repo.git(&["rm", "-rq", "foo"]);
    repo.write("foo", "file\n").commit_all("file");
    let (session, id) = open(&repo);

    repo.write("foo", "my edit\n");
    session.reset(id, "HEAD~1", ResetMode::Hard).unwrap();
    session.undo(id).unwrap();
    assert_eq!(read(&repo, "foo").unwrap(), "my edit\n");
    session.redo(id).unwrap();
    assert_eq!(read(&repo, "foo/deep/x.txt").unwrap(), "x\n");
}

#[test]
fn pruning_the_lfs_store_keeps_what_an_undo_still_needs() {
    let repo = TestRepo::init();
    let object = |fill: char| {
        let oid = fill.to_string().repeat(64);
        let dir = repo
            .path()
            .join(".git/lfs/objects")
            .join(&oid[..2])
            .join(&oid[2..4]);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(&oid), [0xab; 100]).unwrap();
        (dir.join(&oid), oid)
    };
    let (undoable, undoable_oid) = object('2');
    let unused = ['1', '3', '4', '5'].map(|fill| object(fill).0);
    repo.write("a.txt", "1\n").commit_all("init");
    let r = gitgud_core::repo::open(repo.path()).unwrap();
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    repo.write(
        "art.png",
        &format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{undoable_oid}\nsize 100\n"
        ),
    );
    OpLog::for_repo(&r)
        .record_destructive(&r, &git, "Discard art.png", &["art.png".into()], || {
            repo.remove("art.png");
            Ok(())
        })
        .unwrap();

    let (session, id) = open(&repo);
    let stats = session.lfs_cache_stats(id).unwrap();
    assert_eq!((stats.object_count, stats.prunable_count), (5, 4));
    let left = session.lfs_prune(id).unwrap();
    assert_eq!((left.object_count, left.prunable_count), (1, 0));
    assert!(undoable.exists() && unused.iter().all(|path| !path.exists()));
}
