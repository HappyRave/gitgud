use gitgud_core::oplog::Drift;
use gitgud_core::session::Session;
use gitgud_core::testing::{TestRepo, head, paths, read};

fn setup() -> (TestRepo, Session, u32) {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n")
        .write("b.txt", "b\n")
        .write("c.txt", "c\n")
        .commit_all("init");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    (repo, session, id)
}

fn stage(session: &Session, id: u32, path: &str) {
    session
        .write(id, &format!("Stage {path}"), |r, g| {
            r.stage(g, &paths(&[path]))
        })
        .unwrap();
}

fn discard(session: &Session, id: u32, path: &str) {
    let ps = paths(&[path]);
    session
        .write_destructive(id, &format!("Discard {path}"), &ps, |r, g| {
            r.discard(g, &ps)
        })
        .unwrap();
}

fn found(session: &Session, id: u32) -> Option<Drift> {
    session.refresh(id).unwrap().state.unwrap().undo_drift
}

/// What the button says, once undoing was seen to refuse with the same reason.
fn blocked(session: &Session, id: u32) -> Drift {
    let drift = found(session, id).expect("undo is blocked");
    let err = session.undo(id).unwrap_err().to_string();
    assert_eq!(err, format!("Nothing undone. {}", drift.reason));
    drift
}

fn texts(drift: &Drift) -> Vec<(&str, &str)> {
    drift
        .changes
        .iter()
        .map(|c| (c.label.as_str(), c.text.as_str()))
        .collect()
}

#[test]
fn nothing_stands_in_the_way_of_what_gitgud_did_itself() {
    let (repo, session, id) = setup();
    assert_eq!(found(&session, id), None, "an empty log");
    repo.write("a.txt", "1\n").write("b.txt", "2\n");
    stage(&session, id, "a.txt");
    session
        .write(id, "Commit", |r, g| r.commit(g, "one"))
        .unwrap();
    discard(&session, id, "b.txt");

    repo.git(&["status"]);
    repo.write("c.txt", "an edit to another file\n");

    assert_eq!(found(&session, id), None);
    let log = session.op_log(id).unwrap();
    assert!(log.iter().all(|e| e.reachable && e.drift.is_none()));
    session.undo(id).unwrap();
}

#[test]
fn commits_made_since_are_counted_and_the_newest_named() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n");
    stage(&session, id, "a.txt");
    repo.git(&["commit", "-q", "-m", "first"]);

    let drift = blocked(&session, id);
    assert_eq!(drift.short, "1 commit since");
    assert_eq!(drift.title, "1 commit outside gitgud");
    assert_eq!(
        drift.reason,
        "1 commit was made outside gitgud after \"Stage a.txt\"."
    );

    for n in 2..=5 {
        repo.git(&["commit", "-q", "--allow-empty", "-m", &format!("no {n}")]);
    }

    let drift = blocked(&session, id);
    assert_eq!(drift.short, "5 commits since");
    assert_eq!(
        drift.reason,
        "5 commits were made outside gitgud after \"Stage a.txt\"."
    );
    let named: Vec<&str> = drift.changes.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(named, ["no 5", "no 4", "no 3"]);
    assert_eq!(drift.changes[0].commit.as_deref(), Some(&*head(&repo)));
    assert_eq!(drift.more, 2);
    assert!(drift.time.is_some());
}

#[test]
fn a_branch_moved_back_was_moved() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n").commit_all("second");
    session.refresh(id).unwrap();
    repo.write("a.txt", "2\n");
    stage(&session, id, "a.txt");
    repo.git(&["reset", "-q", "--soft", "HEAD~1"]);

    assert_eq!(
        blocked(&session, id).reason,
        "main was moved outside gitgud after \"Stage a.txt\"."
    );
}

#[test]
fn another_branch_is_checked_out() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n");
    stage(&session, id, "a.txt");
    repo.git(&["switch", "-q", "-c", "feature/foam"]);

    let drift = blocked(&session, id);

    assert_eq!(drift.short, "feature/foam is checked out");
    assert_eq!(
        drift.reason,
        "You did this on main, and feature/foam is checked out now."
    );
}

#[test]
fn staged_files_changed() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n");
    stage(&session, id, "a.txt");
    repo.write("a.txt", "2\n")
        .write("new.txt", "n\n")
        .git(&["add", "a.txt", "new.txt"]);
    repo.git(&["rm", "-q", "--cached", "b.txt"]);

    let drift = blocked(&session, id);

    assert_eq!(drift.short, "3 staged files changed");
    assert_eq!(
        drift.reason,
        "3 staged files changed outside gitgud after \"Stage a.txt\"."
    );
    assert_eq!(
        texts(&drift),
        [
            ("changed", "a.txt"),
            ("removed", "b.txt"),
            ("added", "new.txt")
        ]
    );
}

#[test]
fn a_file_it_put_back_was_edited() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "lost work\n");
    discard(&session, id, "a.txt");
    repo.write("a.txt", "a newer edit\n");

    let drift = blocked(&session, id);

    assert_eq!(drift.short, "a.txt edited since");
    assert_eq!(
        drift.reason,
        "a.txt was edited after \"Discard a.txt\". Undoing would overwrite that edit."
    );
    assert_eq!(read(&repo, "a.txt").unwrap(), "a newer edit\n");
}

#[test]
fn an_untracked_file_it_deleted_is_back() {
    let (repo, session, id) = setup();
    repo.write("idea.txt", "only copy\n");
    discard(&session, id, "idea.txt");
    repo.write("idea.txt", "another\n");

    assert_eq!(blocked(&session, id).short, "idea.txt edited since");
}

#[test]
fn a_branch_it_moved_has_new_commits() {
    let (repo, session, id) = setup();
    session
        .write(id, "Create feature/foam", |r, g| {
            g.run(r.root(), &["branch", "feature/foam"], None).map(drop)
        })
        .unwrap();
    let tree = repo.git(&["rev-parse", "HEAD^{tree}"]);
    let commit = repo.git(&["commit-tree", tree.trim(), "-p", "HEAD", "-m", "elsewhere"]);
    repo.git(&["update-ref", "refs/heads/feature/foam", commit.trim()]);

    let drift = blocked(&session, id);

    assert_eq!(drift.short, "feature/foam has new commits");
    assert_eq!(
        drift.reason,
        "feature/foam has new commits since. Undoing would drop them."
    );
}

#[test]
fn a_merge_is_under_way() {
    let (repo, session, id) = setup();
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("a.txt", "theirs\n").commit_all("theirs");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.txt", "ours\n").commit_all("ours");
    repo.write("b.txt", "2\n");
    session.refresh(id).unwrap();
    stage(&session, id, "b.txt");
    session
        .write(id, "Commit", |r, g| r.commit(g, "b"))
        .unwrap();
    assert!(!repo.git_ok(&["merge", "-q", "other"]));

    let drift = blocked(&session, id);

    assert_eq!(drift.short, "a merge is under way");
    assert_eq!(
        drift.reason,
        "A merge was started outside gitgud. Finish or abort it first."
    );
}

#[test]
fn the_stash_list_changed() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n");
    session
        .write_destructive(id, "Stash", &paths(&["a.txt"]), |r, g| {
            g.run(r.root(), &["stash", "push", "-q"], None).map(drop)
        })
        .unwrap();
    repo.write("b.txt", "2\n").git(&["stash", "push", "-q"]);

    assert_eq!(
        blocked(&session, id).reason,
        "The stash list changed outside gitgud after \"Stash\"."
    );
}

#[test]
fn redo_says_what_came_after_the_undo() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n");
    stage(&session, id, "a.txt");
    session.undo(id).unwrap();
    repo.git(&["commit", "-q", "--allow-empty", "-m", "outside"]);

    assert_eq!(
        session.redo(id).unwrap_err().to_string(),
        "Nothing redone. 1 commit was made outside gitgud after undoing \"Stage a.txt\"."
    );
}

#[test]
fn the_log_shows_where_the_outside_changes_are_and_what_they_cut_off() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n").write("b.txt", "2\n");
    stage(&session, id, "a.txt");
    repo.git(&["commit", "-q", "-m", "outside"]);
    session.refresh(id).unwrap();
    stage(&session, id, "b.txt");
    session
        .write(id, "Commit", |r, g| r.commit(g, "b"))
        .unwrap();

    let log = session.op_log(id).unwrap();

    let rows: Vec<(&str, bool, Option<&str>)> = log
        .iter()
        .map(|e| {
            let drift = e.drift.as_ref().map(|d| d.title.as_str());
            (e.action.as_str(), e.reachable, drift)
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("Commit", true, None),
            ("Stage b.txt", true, None),
            ("Stage a.txt", false, Some("1 commit outside gitgud")),
        ]
    );
}

#[test]
fn an_undone_entry_is_no_step_on_the_way_back() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n").write("b.txt", "2\n");
    stage(&session, id, "a.txt");
    stage(&session, id, "b.txt");
    session.undo(id).unwrap();

    let log = session.op_log(id).unwrap();

    assert!(log.iter().all(|e| e.reachable && e.drift.is_none()));
}

#[test]
fn restore_moves_nothing_when_a_step_down_the_way_is_cut_off() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "1\n").write("b.txt", "2\n");
    stage(&session, id, "a.txt");
    let first = session.op_log(id).unwrap()[0].id;
    repo.git(&["commit", "-q", "-m", "outside"]);
    session.refresh(id).unwrap();
    stage(&session, id, "b.txt");
    session
        .write(id, "Commit", |r, g| r.commit(g, "b"))
        .unwrap();
    let tip = head(&repo);

    let err = session.restore_to(id, first).unwrap_err();

    assert_eq!(
        err.to_string(),
        "Nothing restored. 1 commit was made outside gitgud after \"Stage a.txt\"."
    );
    assert_eq!(head(&repo), tip);
    assert!(session.op_log(id).unwrap().iter().all(|e| !e.undone));
}

#[test]
fn restore_moves_nothing_when_a_file_down_the_way_was_edited() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "lost work\n");
    discard(&session, id, "a.txt");
    let first = session.op_log(id).unwrap()[0].id;
    repo.write("b.txt", "2\n");
    stage(&session, id, "b.txt");
    repo.write("a.txt", "a newer edit\n");

    let err = session.restore_to(id, first).unwrap_err();

    assert_eq!(
        err.to_string(),
        "Nothing restored. a.txt was edited after \"Discard a.txt\". \
         Undoing would overwrite that edit."
    );
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "b.txt\n");
    assert_eq!(read(&repo, "a.txt").unwrap(), "a newer edit\n");
}

#[test]
fn restore_moves_nothing_when_a_file_was_edited_between_two_actions_on_it() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "one\n");
    discard(&session, id, "a.txt");
    let first = session.op_log(id).unwrap()[0].id;
    repo.write("a.txt", "two\n");
    discard(&session, id, "a.txt");

    assert!(session.restore_to(id, first).is_err());
    assert_eq!(read(&repo, "a.txt").unwrap(), "a\n");
    session.undo(id).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "two\n");
}

#[test]
fn restore_goes_all_the_way_when_nothing_is_in_the_way() {
    let (repo, session, id) = setup();
    repo.write("a.txt", "lost work\n");
    discard(&session, id, "a.txt");
    let first = session.op_log(id).unwrap()[0].id;
    repo.write("b.txt", "2\n");
    stage(&session, id, "b.txt");
    session
        .write(id, "Commit", |r, g| r.commit(g, "b"))
        .unwrap();

    session.restore_to(id, first).unwrap();

    assert_eq!(read(&repo, "a.txt").unwrap(), "lost work\n");
    assert_eq!(repo.git(&["log", "--format=%s"]), "init\n");
}
