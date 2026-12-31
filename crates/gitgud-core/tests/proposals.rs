use std::sync::atomic::AtomicBool;
use std::time::Duration;

use gitgud_core::cli::GitCli;
use gitgud_core::git::locate;
use gitgud_core::graph::{Graph, GraphOrder};
use gitgud_core::proposals::{
    CreateProposalInput, ProposalStatus, agent_status, approve_proposal, create_proposal,
    get_proposal, list_proposals, reject_proposal, request_changes, wait_for_proposal,
    withdraw_proposal,
};
use gitgud_core::repo;
use gitgud_core::session::Session;
use gitgud_core::testing::{TestRepo, cli};

#[test]
fn a_proposed_hunk_is_replayed_on_a_moved_head_and_undone() {
    let repo = TestRepo::init();
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write("src.txt", "line 1\nline 2\nline 3\nline 10\n")
    .commit_all("initial");

    // Agent modifies tracked file and adds an untracked Unity C# file without `.meta`.
    repo.write("src.txt", "line 1\nline 2\nline 3\nline 10 edited\n");
    repo.write("Assets/NewScript.cs", "class NewScript {}\n");

    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();

    // agent_status detects both tracked and untracked hunks without mutating `.git/index`.
    let st = agent_status(&opened, &git).unwrap();
    assert_eq!(st.files.len(), 2);
    assert!(
        st.risk_flags
            .iter()
            .any(|f| f.kind == "missingMeta" && f.path == "Assets/NewScript.cs")
    );
    let src_file = st.files.iter().find(|f| f.path == "src.txt").unwrap();
    assert_eq!(src_file.hunks.len(), 1);
    let hunk_id = src_file.hunks[0].id.clone();

    let created = create_proposal(
        &opened,
        &git,
        &CreateProposalInput {
            message: "feat: edit line 10".into(),
            why: Some("fixes edge condition".into()),
            agent: Some("claude".into()),
            paths: vec![],
            hunk_ids: vec![hunk_id],
        },
    )
    .unwrap();
    assert_eq!(created.status, ProposalStatus::Pending);
    assert_eq!(created.files, vec!["src.txt"]);

    // Max's real index stays clean (staged count 0).
    let real_status = opened.status().unwrap();
    assert!(real_status.entries.iter().all(|e| e.index.is_none()));

    // Graph splices the active proposal as a dashed ghost row with a proposal label.
    let g = Graph::build(&opened, true, GraphOrder::Ancestor).unwrap();
    let rows = g.rows(&opened, 0, g.len()).unwrap();
    assert!(
        rows.iter()
            .any(|r| r.proposal.as_deref() == Some(created.id.as_str()))
    );

    // Request changes adds comment readable by the agent; move HEAD in parallel to test replay.
    let updated = request_changes(&opened, &created.id, "looks good after rebase", None).unwrap();
    assert_eq!(updated.status, ProposalStatus::ChangesRequested);
    assert_eq!(
        get_proposal(&opened, &created.id).unwrap().comments.len(),
        1
    );

    // Move HEAD cleanly on a different file/line so `head_moved` is true and Approve must replay.
    repo.write("other.txt", "parallel work\n");
    repo.git(&["add", "other.txt"]);
    repo.git(&["commit", "-m", "parallel head commit"]);
    let listed = list_proposals(&opened).unwrap();
    assert!(
        listed
            .iter()
            .find(|p| p.id == created.id)
            .unwrap()
            .head_moved
    );

    // Approve via Session so it commits cleanly onto moved HEAD and is Ctrl+Z undoable.
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    session
        .proposal_approve(sid, &created.id, Some("feat: replayed line 10"), &[])
        .unwrap();
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]).trim(),
        "feat: replayed line 10"
    );
    assert_eq!(
        get_proposal(&opened, &created.id).unwrap().status,
        ProposalStatus::Approved
    );

    // Undo brings HEAD back to `parallel head commit`, and the proposal back to the Inbox.
    session.undo(sid).unwrap();
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]).trim(),
        "parallel head commit"
    );
    let reopened = get_proposal(&opened, &created.id).unwrap();
    assert_eq!(reopened.status, ProposalStatus::ChangesRequested);
    assert_eq!(reopened.message, created.message);
}

#[test]
fn withdrawing_and_rejecting_end_a_proposal() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("initial");
    repo.write("a.txt", "b\n");
    let git = cli();
    let opened = repo::open(repo.path()).unwrap();

    let id = propose(&opened, &git, "a.txt");
    let withdrawn = withdraw_proposal(&opened, &git, &id).unwrap();
    assert_eq!(withdrawn.status, ProposalStatus::Withdrawn);

    let id = propose(&opened, &git, "a.txt");
    let rejected = reject_proposal(&opened, &git, &id, Some("duplicate")).unwrap();
    assert_eq!(rejected.status, ProposalStatus::Rejected);
    assert_eq!(rejected.comments[0].text, "duplicate");
}

#[test]
fn an_id_that_leads_elsewhere_creates_no_file() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("initial");
    let git = cli();
    let opened = repo::open(repo.path()).unwrap();

    for id in ["/../../index", "/../../../index", "/../../made/x"] {
        for refused in [
            withdraw_proposal(&opened, &git, id).unwrap_err(),
            reject_proposal(&opened, &git, id, None).unwrap_err(),
            request_changes(&opened, id, "why", None).unwrap_err(),
            approve_proposal(&opened, &git, id, None, &[], false).unwrap_err(),
        ] {
            assert!(
                refused.to_string().contains("not a proposal id"),
                "{refused}"
            );
        }
    }
    for made in [".git/index.lock", "index.lock", ".git/made"] {
        assert!(!repo.path().join(made).exists(), "{made}");
    }
}

#[test]
fn hunk_ids_survive_nearby_line_shifts_between_status_and_propose() {
    let repo = TestRepo::init();
    let initial: String = (1..=20).map(|i| format!("line {i}\n")).collect();
    repo.write("shift.txt", &initial).commit_all("base");

    let bottom_edit = initial.replace("line 18\n", "line 18 fixed\n");
    repo.write("shift.txt", &bottom_edit);

    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let st1 = agent_status(&opened, &git).unwrap();
    let hunk_id = st1.files[0].hunks[0].id.clone();

    // Max inserts lines above the agent's hunk, shifting its line numbers without changing it.
    let shifted = format!("top a\ntop b\n{bottom_edit}");
    repo.write("shift.txt", &shifted);
    let st2 = agent_status(&opened, &git).unwrap();
    let hunks = &st2.files[0].hunks;
    assert_eq!(hunks.len(), 2);
    assert_eq!(hunks[1].id, hunk_id);

    // Partial hunk matches must refuse rather than silently dropping unknown IDs.
    let partial_err = create_proposal(
        &opened,
        &git,
        &CreateProposalInput {
            message: "mixed hunks".into(),
            why: None,
            agent: Some("claude".into()),
            paths: vec![],
            hunk_ids: vec![hunk_id.clone(), "deadbeef0000".into()],
        },
    )
    .unwrap_err();
    match partial_err {
        gitgud_core::repo::Error::Refused(msg) => assert!(msg.contains("deadbeef0000"), "{msg}"),
        other => panic!("expected Refused error for unknown hunk ID, got {other:?}"),
    }

    let prop = create_proposal(
        &opened,
        &git,
        &CreateProposalInput {
            message: "fix line 18 only".into(),
            why: None,
            agent: Some("claude".into()),
            paths: vec![],
            hunk_ids: vec![hunk_id.clone()],
        },
    )
    .unwrap();
    let proposed_content = repo.git(&["show", &format!("{}:shift.txt", prop.commit_id)]);
    assert!(!proposed_content.contains("top a"));
    assert!(proposed_content.contains("line 18 fixed"));

    // Editing inside the hunk itself invalidates its ID.
    repo.write(
        "shift.txt",
        &shifted.replace("line 18 fixed", "line 18 rewritten"),
    );
    assert!(
        create_proposal(
            &opened,
            &git,
            &CreateProposalInput {
                message: "stale hunk".into(),
                why: None,
                agent: None,
                paths: vec![],
                hunk_ids: vec![hunk_id],
            },
        )
        .is_err()
    );
}

#[test]
fn wait_for_proposal_returns_on_verdict_and_times_out_when_pending() {
    let repo = TestRepo::init();
    repo.write("a.txt", "before\n").commit_all("base");
    repo.write("a.txt", "after\n");

    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let created = create_proposal(
        &opened,
        &git,
        &CreateProposalInput {
            message: "pending item".into(),
            why: None,
            agent: Some("claude".into()),
            paths: vec!["a.txt".into()],
            hunk_ids: vec![],
        },
    )
    .unwrap();

    let wait = |secs| {
        let every = Duration::from_millis(20);
        wait_for_proposal(&opened, &created.id, secs, every, &AtomicBool::new(false)).unwrap()
    };
    let timed_out = wait(0);
    assert!(timed_out.timed_out);
    assert_eq!(timed_out.proposal.status, ProposalStatus::Pending);

    let path = repo.path().to_owned();
    let pid = created.id.clone();
    let updater = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(75));
        let opened2 = repo::open(&path).unwrap();
        request_changes(&opened2, &pid, "please rename", None).unwrap();
    });

    let done = wait(3);
    updater.join().unwrap();
    assert!(!done.timed_out);
    assert_eq!(done.proposal.status, ProposalStatus::ChangesRequested);
    assert_eq!(done.proposal.comments[0].text, "please rename");
}

#[test]
fn risk_flags_name_binaries_and_lfs_pointers_from_the_file_head() {
    let repo = TestRepo::init();
    repo.write(
        ".gitattributes",
        "*.png filter=lfs diff=lfs merge=lfs -text\n",
    )
    .write("a.txt", "a\n")
    .commit_all("base");
    let mut big = vec![0u8; 20_000];
    big[10_000] = b'x';
    std::fs::write(repo.path().join("blob.bin"), &big).unwrap();
    repo.write(
        "tex.png",
        "version https://git-lfs.github.com/spec/v1\noid sha256:aa\nsize 9\n",
    );
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();

    let flags = agent_status(&opened, &git).unwrap().risk_flags;
    let find = |kind: &str, path: &str| flags.iter().find(|f| f.kind == kind && f.path == path);
    assert!(
        find("binaryFile", "blob.bin")
            .unwrap()
            .detail
            .contains("20000 bytes")
    );
    assert!(find("lfsPointer", "tex.png").is_some(), "{flags:?}");
    assert!(
        !flags.iter().any(|f| f.kind == "unlockedLfs"),
        "no lock server: nothing called unlocked"
    );
}

fn propose(opened: &gitgud_core::repo::Repo, git: &GitCli, path: &str) -> String {
    create_proposal(
        opened,
        git,
        &CreateProposalInput {
            message: format!("agent: {path}"),
            why: None,
            agent: Some("claude".into()),
            paths: vec![path.into()],
            hunk_ids: vec![],
        },
    )
    .unwrap()
    .id
}

#[test]
fn a_new_file_staged_then_deleted_is_left_out() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.write("a.txt", "a agent\n").write("gone.txt", "gone\n");
    repo.git(&["add", "gone.txt"]);
    repo.remove("gone.txt");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let input = |paths: &[&str]| CreateProposalInput {
        message: "agent".into(),
        why: None,
        agent: None,
        paths: paths.iter().map(|&p| p.into()).collect(),
        hunk_ids: vec![],
    };
    let all = create_proposal(&opened, &git, &input(&[])).unwrap();
    assert_eq!(all.files, ["a.txt"]);
    let err = create_proposal(&opened, &git, &input(&["gone.txt"])).unwrap_err();
    assert!(
        matches!(&err, gitgud_core::repo::Error::Refused(m) if m.contains("no changes")),
        "{err:?}"
    );
}

#[test]
fn a_proposal_whose_commit_cant_be_kept_leaves_nothing() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.write("a.txt", "a agent\n");
    // A ref where the proposals' folder goes.
    repo.git(&["update-ref", "refs/gitgud/proposals", "HEAD"]);
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    create_proposal(
        &opened,
        &git,
        &CreateProposalInput {
            message: "agent".into(),
            why: None,
            agent: None,
            paths: vec![],
            hunk_ids: vec![],
        },
    )
    .unwrap_err();
    assert_eq!(list_proposals(&opened).unwrap(), []);
}

#[test]
fn risk_flags_see_a_guid_taken_since_the_last_look() {
    let repo = TestRepo::init();
    let meta = "fileFormatVersion: 2\nguid: 22222222222222222222222222222222\n";
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write("Assets/A.cs", "class A {}")
    .write("Assets/A.cs.meta", &meta.replace('2', "1"))
    .commit_all("base");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    repo.write("Assets/A.cs.meta", &meta.replace('2', "3"));
    agent_status(&opened, &git).unwrap();

    repo.write("Assets/A.cs.meta", meta).commit_all("new guid");
    repo.write("Assets/B.cs", "class B {}")
        .write("Assets/B.cs.meta", meta);
    let flags = agent_status(&opened, &git).unwrap().risk_flags;
    assert!(flags.iter().any(|f| f.kind == "guidCollision"), "{flags:?}");
}

#[test]
fn approves_whatever_diff_settings_the_user_has() {
    for (key, value) in [("diff.noprefix", "true"), ("diff.external", "nonexistent")] {
        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("base");
        repo.git(&["config", key, value]);
        repo.write("a.txt", "a agent\n");
        let git = GitCli::new(&locate().unwrap());
        let opened = repo::open(repo.path()).unwrap();
        let id = propose(&opened, &git, "a.txt");
        let session = Session::default();
        let sid = session.open(repo.path()).unwrap().id;
        session
            .proposal_approve(sid, &id, None, &[])
            .unwrap_or_else(|e| panic!("{key}: {e}"));
        assert_eq!(repo.git(&["show", "HEAD:a.txt"]), "a agent\n");
    }
}

/// An agent working from stale files proposes to take a teammate's change back.
#[test]
fn approving_what_undoes_a_commit_waits_for_a_yes() {
    let repo = TestRepo::init();
    repo.write("a.txt", "old\n").commit_all("base");
    repo.write("a.txt", "new\n").commit_all("tweak");
    repo.write("a.txt", "old\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "a.txt");
    repo.git(&["checkout", "-q", "--", "a.txt"]);
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;

    let err = session.proposal_approve(sid, &id, None, &[]).unwrap_err();
    assert!(
        matches!(&err, repo::Error::UndoesCommits(r) if r[0].subject == "tweak"),
        "{err:?}"
    );
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "tweak");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");

    session
        .proposal_approve_anyway(sid, &id, None, &[])
        .unwrap();
    assert_eq!(repo.git(&["show", "HEAD:a.txt"]), "old\n");
}

fn hook(repo: &TestRepo, name: &str, script: &str) {
    let path = repo.path().join(".git/hooks").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// git can't write the file.
#[test]
fn an_approval_taken_back_commits_nothing_and_leaves_the_proposal_open() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.write("a.txt", "a agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "a.txt");
    repo.git(&["checkout", "-q", "--", "a.txt"]);
    repo.git(&["config", "filter.bad.clean", "cat"]);
    repo.git(&["config", "filter.bad.smudge", "grep -v agent"]);
    repo.git(&["config", "filter.bad.required", "true"]);
    repo.write(".git/info/attributes", "*.txt filter=bad\n");
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    session.proposal_approve(sid, &id, None, &[]).unwrap_err();
    let status = get_proposal(&opened, &id).unwrap().status;
    assert!(status.is_open(), "{status:?}");
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "base");
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
    let disk = std::fs::read_to_string(repo.path().join("a.txt")).unwrap();
    assert_eq!(disk, "a\n");
}

#[test]
fn commit_hooks_see_an_approved_proposal_s_files() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.write("a.txt", "a agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "a.txt");
    repo.git(&["checkout", "-q", "--", "a.txt"]);
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;

    hook(&repo, "pre-commit", "cat a.txt >&2; exit 1");
    let err = session.proposal_approve(sid, &id, None, &[]).unwrap_err();
    assert!(err.to_string().contains("a agent"), "{err}");
    assert_eq!(repo.git(&["status", "--porcelain"]), "", "taken back");
    assert!(get_proposal(&opened, &id).unwrap().status.is_open());

    hook(&repo, "pre-commit", "grep -q agent a.txt");
    session.proposal_approve(sid, &id, None, &[]).unwrap();
    assert_eq!(repo.git(&["show", "HEAD:a.txt"]), "a agent\n");
}

#[test]
fn approve_refuses_while_other_changes_are_staged() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n")
        .write("mine.txt", "mine\n")
        .commit_all("base");
    repo.write("a.txt", "a agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "a.txt");

    repo.write("mine.txt", "mine staged\n");
    repo.git(&["add", "mine.txt"]);
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    let err = session.proposal_approve(sid, &id, None, &[]).unwrap_err();
    assert!(
        matches!(&err, gitgud_core::repo::Error::Refused(m) if m.contains("Unstage")),
        "{err:?}"
    );
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "base");
    assert_eq!(
        repo.git(&["diff", "--cached", "--name-only"]).trim(),
        "mine.txt"
    );
    assert_eq!(
        get_proposal(&opened, &id).unwrap().status,
        ProposalStatus::Pending
    );
}

#[test]
fn approving_without_a_commit_stages_beside_what_is_staged_and_undoes() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n")
        .write("mine.txt", "mine\n")
        .commit_all("base");
    repo.write("a.txt", "a agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "a.txt");
    repo.git(&["checkout", "-q", "--", "a.txt"]);
    repo.write("mine.txt", "mine staged\n");
    repo.git(&["add", "mine.txt"]);
    let hidden = format!("refs/gitgud/proposals/{id}");
    let has_ref = || repo.git_ok(&["rev-parse", "-q", "--verify", &hidden]);
    let review = || {
        let prop = get_proposal(&opened, &id).unwrap();
        (prop.status, prop.staged)
    };

    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    session.proposal_stage(sid, &id, &[]).unwrap();
    let staged = "M  a.txt\nM  mine.txt\n";
    assert_eq!(repo.git(&["status", "--porcelain"]), staged);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "base");
    assert_eq!(review(), (ProposalStatus::Approved, true));
    assert!(!has_ref());

    session.undo(sid).unwrap();
    assert_eq!(repo.git(&["status", "--porcelain"]), "M  mine.txt\n");
    assert_eq!(review(), (ProposalStatus::Pending, false));
    assert!(has_ref());

    session.redo(sid).unwrap();
    assert_eq!(repo.git(&["status", "--porcelain"]), staged);
    assert_eq!(review(), (ProposalStatus::Approved, true));
    assert!(!has_ref());
}

#[test]
fn undoing_an_approval_keeps_the_review_so_far() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.write("a.txt", "a agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "a.txt");
    request_changes(&opened, &id, "one more test", None).unwrap();
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    session.proposal_stage(sid, &id, &[]).unwrap();
    session.undo(sid).unwrap();
    let prop = get_proposal(&opened, &id).unwrap();
    assert_eq!(prop.status, ProposalStatus::ChangesRequested);
    assert_eq!(prop.comments.len(), 1);
}

/// The usual case: the agent's edits are still in the files, some of them staged by hand.
#[test]
fn staging_a_proposal_takes_what_is_staged_already() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.write("a.txt", "a agent\n").write("new.txt", "new\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let ids = ["a.txt", "new.txt"].map(|path| propose(&opened, &git, path));
    repo.git(&["add", "."]);
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    for id in &ids {
        session.proposal_stage(sid, id, &[]).unwrap();
    }
    assert_eq!(
        repo.git(&["status", "--porcelain"]),
        "M  a.txt\nA  new.txt\n"
    );
}

#[test]
fn staging_a_proposal_that_clashes_leaves_everything_as_it_was() {
    let repo = TestRepo::init();
    repo.write("a.txt", "one\n")
        .write("mine.txt", "mine\n")
        .commit_all("base");
    repo.write("a.txt", "agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "a.txt");
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;

    repo.write("mine.txt", "mine staged\n");
    let clash = |staged: bool, status: &str| {
        repo.write("a.txt", "my own\n");
        repo.git(&["add", if staged { "." } else { "mine.txt" }]);
        let err = session.proposal_stage(sid, &id, &[]).unwrap_err();
        assert!(matches!(err, repo::Error::Refused(_)), "{err:?}");
        assert_eq!(repo.git(&["status", "--porcelain"]), status);
        assert_eq!(
            std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
            "my own\n"
        );
        assert_eq!(
            get_proposal(&opened, &id).unwrap().status,
            ProposalStatus::Pending
        );
    };
    clash(false, " M a.txt\nM  mine.txt\n");
    clash(true, "M  a.txt\nM  mine.txt\n");
}

#[test]
fn staging_a_proposal_waits_for_a_merge_to_end() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.write("b.txt", "b\n").commit_all("side");
    repo.git(&["checkout", "-q", "-"]);
    repo.write("a.txt", "a agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "a.txt");
    repo.git(&["checkout", "-q", "--", "a.txt"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-commit", "side"]);
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    let err = session.proposal_stage(sid, &id, &[]).unwrap_err();
    assert!(err.to_string().contains("merge"), "{err}");
    assert_eq!(repo.git(&["status", "--porcelain"]), "A  b.txt\n");
}

#[test]
fn approves_a_submodule_bump() {
    let lib = TestRepo::init();
    lib.write("lib.txt", "one\n").commit_all("one");
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        lib.path().to_str().unwrap(),
        "Packages/lib",
    ]);
    repo.commit_all("add lib");
    lib.write("lib.txt", "two\n").commit_all("two");
    let bump = lib.git(&["rev-parse", "HEAD"]).trim().to_owned();
    repo.git(&["-C", "Packages/lib", "fetch", "-q"]);
    repo.git(&["-C", "Packages/lib", "checkout", "-q", &bump]);

    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "Packages/lib");
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    session.proposal_approve(sid, &id, None, &[]).unwrap();

    assert_eq!(
        repo.git(&["rev-parse", "HEAD:Packages/lib"]).trim(),
        bump,
        "the commit has the new version"
    );
    assert_eq!(repo.git(&["status", "--porcelain"]).trim(), "");
    assert_eq!(
        get_proposal(&opened, &id).unwrap().status,
        ProposalStatus::Approved
    );
}

#[test]
fn approve_that_cannot_replay_leaves_the_index_as_it_was() {
    let repo = TestRepo::init();
    repo.write("a.txt", "one\n").commit_all("base");
    repo.write("a.txt", "agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "a.txt");

    repo.write("a.txt", "mine\n").commit_all("mine");
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    let err = session.proposal_approve(sid, &id, None, &[]).unwrap_err();
    assert!(
        matches!(err, gitgud_core::repo::Error::Refused(_)),
        "{err:?}"
    );
    assert_eq!(repo.git(&["ls-files", "-u"]), "");
    assert!(repo.git_ok(&["diff", "--cached", "--quiet"]));
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "mine");
}

#[test]
fn approving_one_file_takes_its_name_literally() {
    let repo = TestRepo::init();
    repo.write("a[1].txt", "one\n")
        .write("a1.txt", "one\n")
        .commit_all("base");
    repo.write("a[1].txt", "agent\n").write("a1.txt", "agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = create_proposal(
        &opened,
        &git,
        &CreateProposalInput {
            message: "agent: both".into(),
            why: None,
            agent: None,
            paths: vec!["a[1].txt".into(), "a1.txt".into()],
            hunk_ids: vec![],
        },
    )
    .unwrap()
    .id;
    repo.git(&["checkout", "--", "."]);

    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    session
        .proposal_approve(sid, &id, None, &["a[1].txt".into()])
        .unwrap();

    assert_eq!(
        repo.git(&["show", "--name-only", "--format=", "HEAD"]),
        "a[1].txt\n"
    );
}

#[test]
fn approve_writes_the_proposal_into_files_left_as_they_were_at_head() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n")
        .write("dir/b c.txt", "b\n")
        .commit_all("base");
    repo.write("a.txt", "a agent\n")
        .write("dir/b c.txt", "b agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = create_proposal(
        &opened,
        &git,
        &CreateProposalInput {
            message: "agent: both".into(),
            why: None,
            agent: Some("claude".into()),
            paths: vec!["a.txt".into(), "dir/b c.txt".into()],
            hunk_ids: vec![],
        },
    )
    .unwrap()
    .id;
    repo.git(&["checkout", "--", "."]);

    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    session.proposal_approve(sid, &id, None, &[]).unwrap();
    for (path, text) in [("a.txt", "a agent\n"), ("dir/b c.txt", "b agent\n")] {
        let disk = std::fs::read_to_string(repo.path().join(path)).unwrap();
        assert_eq!(disk.replace("\r\n", "\n"), text, "{path}");
    }
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn approve_keeps_non_utf8_bytes() {
    let repo = TestRepo::init();
    repo.write("latin1.txt", "caf\n").commit_all("base");
    let latin1 = b"caf\xe9\n";
    std::fs::write(repo.path().join("latin1.txt"), latin1).unwrap();
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let id = propose(&opened, &git, "latin1.txt");

    // HEAD moves so approval has to replay the patch.
    repo.write("other.txt", "x\n");
    repo.git(&["add", "other.txt"]);
    repo.git(&["commit", "-m", "other"]);
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    session.proposal_approve(sid, &id, None, &[]).unwrap();
    let blob = std::process::Command::new("git")
        .args(["show", "HEAD:latin1.txt"])
        .current_dir(repo.path())
        .output()
        .unwrap()
        .stdout;
    assert_eq!(blob, latin1);
}

#[test]
fn session_rejects_several_and_stops_at_a_finalized_one() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n")
        .write("b.txt", "b\n")
        .write("c.txt", "c\n")
        .commit_all("base");
    repo.write("a.txt", "a agent\n")
        .write("b.txt", "b agent\n")
        .write("c.txt", "c agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let a = propose(&opened, &git, "a.txt");
    let b = propose(&opened, &git, "b.txt");
    let c = propose(&opened, &git, "c.txt");
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;

    session
        .proposal_reject(sid, &[a.clone(), b.clone()], None)
        .unwrap();
    for id in [&a, &b] {
        assert_eq!(
            get_proposal(&opened, id).unwrap().status,
            ProposalStatus::Rejected
        );
        let ref_name = format!("refs/gitgud/proposals/{id}");
        assert!(!repo.git_ok(&["rev-parse", "--verify", "--quiet", &ref_name]));
    }

    let err = session
        .proposal_reject(sid, &[a.clone(), c.clone()], None)
        .unwrap_err();
    assert!(
        matches!(&err, gitgud_core::repo::Error::Refused(m) if m.contains("finalized")),
        "{err:?}"
    );
    assert_eq!(
        get_proposal(&opened, &c).unwrap().status,
        ProposalStatus::Pending
    );
}

#[test]
fn a_proposal_that_cant_be_read_is_listed_with_its_reason_and_can_be_removed() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n")
        .write("b.txt", "b\n")
        .commit_all("base");
    repo.write("a.txt", "a agent\n").write("b.txt", "b agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let fine = propose(&opened, &git, "a.txt");
    let newer = propose(&opened, &git, "b.txt");
    let file = repo
        .path()
        .join(format!(".git/gitgud/proposals/{newer}.json"));
    let body = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, body.replace("\"pending\"", "\"onHold\"")).unwrap();
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;

    let inbox = session.proposals_list(sid).unwrap();
    let ids: Vec<&str> = inbox.proposals.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, [fine.as_str()]);
    assert_eq!(inbox.unreadable.len(), 1);
    assert_eq!(inbox.unreadable[0].id, newer);
    assert!(
        inbox.unreadable[0].reason.contains("onHold"),
        "{:?}",
        inbox.unreadable
    );

    let err = session.proposal_remove(sid, &fine).unwrap_err();
    assert!(
        matches!(&err, gitgud_core::repo::Error::Refused(m) if m.contains("reject it")),
        "{err:?}"
    );
    session.proposal_remove(sid, &newer).unwrap();
    let inbox = session.proposals_list(sid).unwrap();
    assert_eq!((inbox.proposals.len(), inbox.unreadable.len()), (1, 0));
    let ref_name = format!("refs/gitgud/proposals/{newer}");
    assert!(!repo.git_ok(&["rev-parse", "--verify", "--quiet", &ref_name]));
    // One whose commit is gone too.
    std::fs::write(&file, "{").unwrap();
    session.proposal_remove(sid, &newer).unwrap();
    assert!(!file.exists());
}

#[test]
fn finalized_proposals_stay_final_and_ids_must_be_ours() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n")
        .write("b.txt", "b\n")
        .commit_all("base");
    repo.write("a.txt", "a agent\n").write("b.txt", "b agent\n");
    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let approved = propose(&opened, &git, "a.txt");
    let rejected = propose(&opened, &git, "b.txt");

    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    session.proposal_approve(sid, &approved, None, &[]).unwrap();
    assert!(withdraw_proposal(&opened, &git, &approved).is_err());
    assert_eq!(
        get_proposal(&opened, &approved).unwrap().status,
        ProposalStatus::Approved
    );

    let closed = reject_proposal(&opened, &git, &rejected, Some("not now")).unwrap();
    assert_eq!(closed.comments[0].author, "gitgud tests");
    assert!(withdraw_proposal(&opened, &git, &rejected).is_err());

    for bad in ["../../config", "a/b", ""] {
        assert!(
            matches!(
                get_proposal(&opened, bad),
                Err(gitgud_core::repo::Error::Refused(_))
            ),
            "{bad}"
        );
    }
}

#[test]
fn approve_rejects_invalid_selected_paths_and_preserves_unstaged_hunks() {
    let repo = TestRepo::init();
    let base: String = (1..=12).map(|i| format!("line {i}\n")).collect();
    repo.write("work.txt", &base).commit_all("base");
    repo.write("outside.txt", "keep me\n");

    let two_hunks = base
        .replace("line 2\n", "line 2 agent\n")
        .replace("line 11\n", "line 11 human\n");
    repo.write("work.txt", &two_hunks);

    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let st = agent_status(&opened, &git).unwrap();
    let work = st.files.iter().find(|f| f.path == "work.txt").unwrap();
    assert_eq!(work.hunks.len(), 2);

    let prop = create_proposal(
        &opened,
        &git,
        &CreateProposalInput {
            message: "feat: top hunk only".into(),
            why: None,
            agent: Some("claude".into()),
            paths: vec![],
            hunk_ids: vec![work.hunks[0].id.clone()],
        },
    )
    .unwrap();

    // Unproposed and traversal selected_paths must be rejected without touching files.
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    assert!(
        session
            .proposal_approve(sid, &prop.id, None, &["outside.txt".into()])
            .is_err()
    );
    assert!(
        session
            .proposal_approve(sid, &prop.id, None, &["../outside.txt".into()])
            .is_err()
    );
    assert!(repo.path().join("outside.txt").exists());

    // Approving top hunk preserves unstaged bottom hunk on work.txt.
    session.proposal_approve(sid, &prop.id, None, &[]).unwrap();
    let disk = std::fs::read_to_string(repo.path().join("work.txt")).unwrap();
    assert!(disk.contains("line 2 agent\n"));
    assert!(disk.contains("line 11 human\n"), "{disk}");
    assert_eq!(
        repo.git(&["show", "HEAD:work.txt"]),
        base.replace("line 2\n", "line 2 agent\n")
    );
}

#[test]
fn untracked_hunks_and_partially_staged_hunks_stay_distinct_and_isolated() {
    let repo = TestRepo::init();
    let base: String = (1..=12).map(|i| format!("line {i}\n")).collect();
    repo.write("mix.txt", &base).commit_all("base");

    // Stage top change, leave identical/unrelated bottom change unstaged, plus an untracked file.
    let staged_v = base.replace("line 2\n", "line 2 change\n");
    repo.write("mix.txt", &staged_v).git(&["add", "mix.txt"]);
    let full_v = staged_v.replace("line 11\n", "line 11 change\n");
    repo.write("mix.txt", &full_v);
    repo.write("new_file.txt", "alpha\nbeta\n");

    let git = GitCli::new(&locate().unwrap());
    let opened = repo::open(repo.path()).unwrap();
    let st = agent_status(&opened, &git).unwrap();

    let untracked = st.files.iter().find(|f| f.path == "new_file.txt").unwrap();
    assert_eq!(untracked.hunks.len(), 1, "untracked files expose hunks");

    let mix = st.files.iter().find(|f| f.path == "mix.txt").unwrap();
    assert_eq!(mix.hunks.len(), 2);
    assert_ne!(
        mix.hunks[0].id, mix.hunks[1].id,
        "staged and unstaged hunks must have distinct IDs"
    );

    let unstaged_id = mix
        .hunks
        .iter()
        .find(|h| h.side == gitgud_core::worktree::Side::Unstaged)
        .unwrap()
        .id
        .clone();

    let prop = create_proposal(
        &opened,
        &git,
        &CreateProposalInput {
            message: "feat: unstaged + untracked hunks only".into(),
            why: None,
            agent: Some("claude".into()),
            paths: vec![],
            hunk_ids: vec![unstaged_id, untracked.hunks[0].id.clone()],
        },
    )
    .unwrap();

    let committed_mix = repo.git(&["show", &format!("{}:mix.txt", prop.commit_id)]);
    assert!(
        !committed_mix.contains("line 2 change"),
        "unselected staged hunk must stay out: {committed_mix}"
    );
    assert!(
        committed_mix.contains("line 11 change"),
        "selected unstaged hunk must be included: {committed_mix}"
    );
    assert_eq!(
        repo.git(&["show", &format!("{}:new_file.txt", prop.commit_id)]),
        "alpha\nbeta\n"
    );
}
