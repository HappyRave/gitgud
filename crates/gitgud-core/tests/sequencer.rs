use gitgud_core::sequencer::{SequencerKind, SequencerStep};
use gitgud_core::session::Session;
use gitgud_core::testing::{TestRepo, head};

fn read(repo: &TestRepo, path: &str) -> String {
    std::fs::read_to_string(repo.path().join(path)).unwrap()
}

#[test]
fn cherry_pick_and_revert_clean_and_undoable() {
    let repo = TestRepo::init();
    repo.write("a.txt", "base\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("b.txt", "from other\n").commit_all("add b");
    let target = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    repo.git(&["checkout", "-q", "main"]);

    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let git = &*session.git().unwrap();
    assert!(
        session
            .get(id)
            .unwrap()
            .repo
            .predict_cherry_pick(git, &target)
            .unwrap()
            .is_empty()
    );

    session.cherry_pick(id, &target).unwrap();
    assert_eq!(read(&repo, "b.txt"), "from other\n");
    assert!(session.sequencer_state(id).unwrap().is_none());

    let picked = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    session.revert_commit(id, &picked).unwrap();
    assert!(!repo.path().join("b.txt").exists());
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]).trim(),
        "Revert \"add b\""
    );

    session.undo(id).unwrap();
    assert_eq!(read(&repo, "b.txt"), "from other\n");
    session.undo(id).unwrap();
    assert!(!repo.path().join("b.txt").exists());
    session.redo(id).unwrap();
    assert_eq!(read(&repo, "b.txt"), "from other\n");
}

#[test]
fn a_revert_is_predicted_to_conflict_only_where_later_commits_changed_the_same_lines() {
    let repo = TestRepo::init();
    repo.write("a.txt", "one\n")
        .write("b.txt", "one\n")
        .commit_all("base");
    repo.write("a.txt", "two\n")
        .write("b.txt", "two\n")
        .commit_all("change both");
    let both = head(&repo);
    repo.write("a.txt", "three\n").commit_all("change a again");
    let last = head(&repo);

    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let git = &*session.git().unwrap();
    let predict = |commit: &str| {
        let repo = session.get(id).unwrap().repo;
        repo.predict_revert(git, commit).unwrap()
    };
    assert_eq!(predict(&both), ["a.txt"]);
    assert!(predict(&last).is_empty());
    assert_eq!(repo.git(&["status", "--porcelain"]), "");

    session.revert_commit(id, &both).unwrap();
    let stopped = session.sequencer_state(id).unwrap().unwrap();
    let paths: Vec<_> = stopped.conflicts.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["a.txt"], "git stops on the predicted file");
}

#[test]
fn a_stopped_cherry_pick_blocks_merges_rebases_and_history_edits() {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n2\n3\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("a.txt", "1\nother\n3\n")
        .commit_all("other edit");
    let target = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "1\nmain\n3\n").commit_all("main edit");
    repo.write("b.txt", "b\n").commit_all("second on main");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session.cherry_pick(id, &target).unwrap();
    assert!(session.sequencer_state(id).unwrap().is_some());

    let refused = |e: gitgud_core::repo::Error| {
        assert!(
            e.to_string().contains("cherry-pick is already in progress"),
            "{e}"
        );
    };
    refused(session.merge(id, "other").unwrap_err());
    refused(session.history_plan(id, "HEAD~1").unwrap_err());
}

#[test]
fn conflicted_cherry_pick_resolves_continues_and_undoes() {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n2\n3\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("a.txt", "1\nother\n3\n")
        .commit_all("other edit");
    let target = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "1\nmain\n3\n").commit_all("main edit");

    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let git = &*session.git().unwrap();
    assert_eq!(
        session
            .get(id)
            .unwrap()
            .repo
            .predict_cherry_pick(git, &target)
            .unwrap(),
        ["a.txt"]
    );

    session.cherry_pick(id, &target).unwrap();
    let state = session.sequencer_state(id).unwrap().unwrap();
    assert_eq!(state.kind, SequencerKind::CherryPick);
    assert_eq!(state.subject, "other edit");
    assert_eq!(state.conflicts.len(), 1);
    assert!(!state.conflicts[0].resolved);

    session
        .resolve_with(id, "a.txt", "1\nmain\nother\n3\n", "use both")
        .unwrap();
    session.sequencer_step(id, SequencerStep::Continue).unwrap();
    assert!(session.sequencer_state(id).unwrap().is_none());
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "other edit");

    session.undo(id).unwrap();
    assert!(session.sequencer_state(id).unwrap().is_some());
    session.sequencer_step(id, SequencerStep::Abort).unwrap();
    assert!(session.sequencer_state(id).unwrap().is_none());
    assert_eq!(read(&repo, "a.txt"), "1\nmain\n3\n");
}

#[test]
fn multi_commit_external_cherry_pick_updates_state_on_second_conflict() {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n")
        .write("b.txt", "1\n")
        .commit_all("base");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("a.txt", "other-a\n").commit_all("c1");
    let c1 = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    repo.write("b.txt", "other-b\n").commit_all("c2");
    let c2 = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();

    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "main-a\n")
        .write("b.txt", "main-b\n")
        .commit_all("main");

    let _ = std::process::Command::new("git")
        .args(["cherry-pick", &c1, &c2])
        .current_dir(repo.path())
        .output()
        .unwrap();

    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let st1 = session.sequencer_state(id).unwrap().unwrap();
    assert_eq!(st1.subject, "c1");
    session
        .resolve_with(id, "a.txt", "resolved-a\n", "keep")
        .unwrap();
    session.sequencer_step(id, SequencerStep::Continue).unwrap();

    let st2 = session.sequencer_state(id).unwrap().unwrap();
    assert_eq!(st2.subject, "c2");
    assert_eq!(st2.conflicts[0].path, "b.txt");
    session.sequencer_step(id, SequencerStep::Abort).unwrap();
}
