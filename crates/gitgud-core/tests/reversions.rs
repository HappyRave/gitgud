//! Stale files on disk don't get to undo someone's commit unnoticed.

use gitgud_core::branches::Distance;
use gitgud_core::ops::{CommitOptions, ResetMode};
use gitgud_core::repo::Error;
use gitgud_core::reversions::Reversion;
use gitgud_core::session::Session;
use gitgud_core::testing::{TestRepo, head, read, rev};

fn paths(ps: &[&str]) -> Vec<String> {
    ps.iter().map(|p| (*p).to_owned()).collect()
}

fn open(repo: &TestRepo) -> (Session, u32) {
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    (session, id)
}

/// What going back to an older version is reported as: the commit's subject and the files.
fn flagged(session: &Session, id: u32) -> Vec<(String, Vec<String>)> {
    session
        .staged_reversions(id)
        .unwrap()
        .into_iter()
        .map(|r| (r.subject, r.paths))
        .collect()
}

/// A teammate's "tweak" on top of "base", changing Horde/A.cs and b.txt.
fn tweaked() -> TestRepo {
    let repo = TestRepo::init();
    repo.write("Horde/A.cs", "old\n")
        .write("b.txt", "old\n")
        .write("mine.txt", "1\n")
        .commit_all("base");
    repo.write("Horde/A.cs", "new\n").write("b.txt", "new\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-q", "--author=JG <jg@t.invalid>", "-m", "tweak"]);
    repo
}

#[test]
fn stale_files_are_flagged_with_the_commit_they_undo_and_real_edits_are_not() {
    let repo = tweaked();
    repo.write("later.txt", "x\n").commit_all("later");
    repo.write("Horde/A.cs", "old\n")
        .write("b.txt", "old\n")
        .write("mine.txt", "2\n");
    let (session, id) = open(&repo);
    assert_eq!(session.staged_reversions(id).unwrap(), [], "nothing staged");

    session
        .stage(id, &paths(&["Horde/A.cs", "b.txt", "mine.txt"]))
        .unwrap();
    let tweak = rev(&repo, "HEAD~1");
    assert_eq!(
        session.staged_reversions(id).unwrap(),
        [Reversion {
            short_id: tweak[..7].to_owned(),
            commit: tweak,
            subject: "tweak".into(),
            author: "JG".into(),
            paths: paths(&["Horde/A.cs", "b.txt"]),
        }]
    );

    session.unstage(id, &paths(&["b.txt"])).unwrap();
    assert_eq!(
        flagged(&session, id),
        [("tweak".to_owned(), paths(&["Horde/A.cs"]))]
    );
}

#[test]
fn a_mixed_reset_to_a_newer_commit_then_stage_all_is_flagged() {
    let repo = tweaked();
    let tweak = head(&repo);
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    let (session, id) = open(&repo);
    session.reset(id, &tweak, ResetMode::Mixed).unwrap();
    session.stage(id, &paths(&["Horde/A.cs", "b.txt"])).unwrap();
    assert_eq!(
        flagged(&session, id),
        [("tweak".to_owned(), paths(&["Horde/A.cs", "b.txt"]))]
    );
}

#[test]
fn a_change_a_merge_brought_in_is_flagged_at_its_own_commit() {
    let repo = TestRepo::init();
    repo.write("a.txt", "old\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.write("a.txt", "new\n").commit_all("theirs");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("b.txt", "b\n").commit_all("mine");
    repo.git(&["merge", "-q", "--no-edit", "side"]);
    repo.write("a.txt", "old\n");
    let (session, id) = open(&repo);
    session.stage(id, &paths(&["a.txt"])).unwrap();
    assert_eq!(
        flagged(&session, id),
        [("theirs".to_owned(), paths(&["a.txt"]))]
    );
}

#[test]
fn files_several_commits_back_name_the_commit_that_first_replaced_them() {
    let repo = TestRepo::init();
    for (text, subject) in [("1\n", "one"), ("2\n", "two"), ("3\n", "three")] {
        repo.write("a.txt", text).commit_all(subject);
    }
    let (session, id) = open(&repo);
    for (text, subject) in [("1\n", "two"), ("2\n", "three")] {
        repo.write("a.txt", text);
        session.stage(id, &paths(&["a.txt"])).unwrap();
        assert_eq!(
            flagged(&session, id),
            [(subject.to_owned(), paths(&["a.txt"]))]
        );
    }
}

#[test]
fn a_deleted_file_coming_back_is_flagged_and_a_deletion_is_not() {
    let repo = TestRepo::init();
    repo.write("gone.txt", "g\n")
        .write("a.txt", "a\n")
        .commit_all("base");
    std::fs::remove_file(repo.path().join("gone.txt")).unwrap();
    repo.commit_all("clean up");
    repo.write("gone.txt", "g\n");
    std::fs::remove_file(repo.path().join("a.txt")).unwrap();
    let (session, id) = open(&repo);
    session.stage(id, &paths(&["gone.txt", "a.txt"])).unwrap();
    assert_eq!(
        flagged(&session, id),
        [("clean up".to_owned(), paths(&["gone.txt"]))]
    );
}

#[test]
fn nothing_is_flagged_without_commits_or_while_a_merge_is_stopped() {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n");
    let (session, id) = open(&repo);
    session.stage(id, &paths(&["a.txt"])).unwrap();
    assert_eq!(flagged(&session, id), []);

    let repo = tweaked();
    repo.git(&["checkout", "-q", "-b", "side", "HEAD~1"]);
    repo.write("mine.txt", "side\n").commit_all("side");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("mine.txt", "main\n").commit_all("main");
    assert!(!repo.git_ok(&["merge", "side"]));
    repo.write("b.txt", "old\n");
    let (session, id) = open(&repo);
    session.stage(id, &paths(&["b.txt"])).unwrap();
    assert_eq!(flagged(&session, id), []);
}

/// "fast": everything staged and committed before the notice had a chance to load.
#[test]
fn a_commit_undoing_someone_elses_is_refused_until_confirmed() {
    let repo = tweaked();
    repo.write("Horde/A.cs", "old\n")
        .write("b.txt", "old\n")
        .write("mine.txt", "2\n");
    let (session, id) = open(&repo);
    session
        .stage(id, &paths(&["Horde/A.cs", "b.txt", "mine.txt"]))
        .unwrap();
    let before = head(&repo);
    let log = session.op_log(id).unwrap().len();

    let refused = session
        .commit_with(id, "my work", CommitOptions::default())
        .unwrap_err();
    let Error::UndoesCommits(undone) = &refused else {
        panic!("{refused}");
    };
    assert_eq!(undone[0].author, "JG");
    assert_eq!(undone[0].paths, paths(&["Horde/A.cs", "b.txt"]));
    assert!(refused.to_string().contains("\"tweak\" by JG"), "{refused}");
    assert_eq!(head(&repo), before);
    assert_eq!(session.op_log(id).unwrap().len(), log);

    let confirmed = CommitOptions {
        undo_commits: true,
        ..CommitOptions::default()
    };
    session.commit_with(id, "my work", confirmed).unwrap();
    assert_eq!(repo.git(&["show", "HEAD:b.txt"]), "old\n");
}

/// Eleven lines; mine is the second, JG's the tenth.
fn numbered(mine: &str, theirs: &str) -> String {
    format!("1\n{mine}\n3\n4\n5\n6\n7\n8\n9\n{theirs}\n11\n")
}

fn commit_as_jg(repo: &TestRepo, subject: &str) {
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-q", "--author=JG <jg@t.invalid>", "-m", subject]);
}

/// JG's "their line" on top of my "base".
fn their_line() -> TestRepo {
    let repo = TestRepo::init();
    repo.write("a.cs", &numbered("2", "10")).commit_all("base");
    repo.write("a.cs", &numbered("2", "theirs"));
    commit_as_jg(&repo, "their line");
    repo
}

#[test]
fn a_stale_file_with_an_edit_of_mine_is_flagged() {
    let repo = their_line();
    let (session, id) = open(&repo);
    let staged = |text: &str| {
        repo.write("a.cs", text);
        session.stage(id, &paths(&["a.cs"])).unwrap();
        flagged(&session, id)
    };
    let undone = [("their line".to_owned(), paths(&["a.cs"]))];
    assert_eq!(staged(&numbered("mine", "10")), undone);
    assert_eq!(staged(&numbered("2", "10").replace('\n', "\r\n")), undone);
    assert_eq!(staged(&numbered("mine", "theirs")), []);
    assert_eq!(staged(&numbered("2", "better")), []);
}

#[test]
fn going_back_to_my_side_of_a_merge_is_flagged() {
    let repo = TestRepo::init();
    repo.write("a.cs", &numbered("2", "10")).commit_all("base");
    repo.git(&["checkout", "-q", "-b", "theirs"]);
    repo.write("a.cs", &numbered("2", "theirs"));
    commit_as_jg(&repo, "their line");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.cs", &numbered("mine", "10"))
        .commit_all("mine");
    repo.git(&["merge", "-q", "--no-edit", "theirs"]);
    repo.write("a.cs", &numbered("mine", "10"));
    let (session, id) = open(&repo);
    session.stage(id, &paths(&["a.cs"])).unwrap();
    assert_eq!(
        flagged(&session, id),
        [("their line".to_owned(), paths(&["a.cs"]))]
    );
}

#[test]
fn a_discard_restored_after_a_pull_is_flagged() {
    let repo = their_line();
    let theirs = head(&repo);
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    let (session, id) = open(&repo);
    repo.write("a.cs", &numbered("mine", "10"));
    session.discard(id, &paths(&["a.cs"])).unwrap();
    let discard = session.op_log(id).unwrap()[0].id;
    session.fast_forward(id, &theirs).unwrap();
    session.restore_files(id, discard).unwrap();
    session.stage(id, &paths(&["a.cs"])).unwrap();
    assert!(matches!(
        session.commit_with(id, "mine", CommitOptions::default()),
        Err(Error::UndoesCommits(_))
    ));
}

#[test]
fn deleting_all_someone_elses_commit_added_is_flagged_unless_moved() {
    let repo = tweaked();
    repo.write("New.cs", "n\n").write("New2.cs", "n2\n");
    commit_as_jg(&repo, "new files");
    let added = head(&repo);
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    let (session, id) = open(&repo);
    session.reset(id, &added, ResetMode::Mixed).unwrap();
    let both = paths(&["New.cs", "New2.cs"]);
    session.stage(id, &both).unwrap();
    assert_eq!(flagged(&session, id), [("new files".to_owned(), both)]);

    repo.git(&["reset", "-q", "--hard"]);
    repo.git(&["mv", "New.cs", "Moved.cs"]);
    repo.git(&["mv", "New2.cs", "Moved2.cs"]);
    session.refresh(id).unwrap();
    assert_eq!(flagged(&session, id), []);
}

#[test]
fn an_amend_may_take_back_its_own_commit_but_not_an_earlier_one() {
    let repo = tweaked();
    repo.write("mine.txt", "2\n").commit_all("mine");
    let (session, id) = open(&repo);
    let amend = || CommitOptions {
        amend: true,
        ..CommitOptions::default()
    };

    repo.write("b.txt", "old\n");
    session.stage(id, &paths(&["b.txt"])).unwrap();
    assert!(matches!(
        session.commit_with(id, "mine", amend()),
        Err(Error::UndoesCommits(_))
    ));
    session.unstage(id, &paths(&["b.txt"])).unwrap();

    repo.write("mine.txt", "1\n").write("new.txt", "n\n");
    session.stage(id, &paths(&["mine.txt", "new.txt"])).unwrap();
    session.commit_with(id, "mine", amend()).unwrap();
    assert_eq!(repo.git(&["show", "HEAD:mine.txt"]), "1\n");
}

#[test]
fn files_the_undone_commit_added_are_named_with_it() {
    let repo = tweaked();
    repo.write("b.txt", "newer\n")
        .write("added.txt", "a\n")
        .commit_all("feature");
    repo.write("b.txt", "new\n");
    std::fs::remove_file(repo.path().join("added.txt")).unwrap();
    let (session, id) = open(&repo);
    session.stage(id, &paths(&["b.txt", "added.txt"])).unwrap();
    assert_eq!(
        flagged(&session, id),
        [("feature".to_owned(), paths(&["added.txt", "b.txt"]))]
    );
}

#[test]
fn head_distance_counts_both_sides() {
    let repo = tweaked();
    repo.git(&["checkout", "-q", "-b", "side", "HEAD~1"]);
    repo.write("s.txt", "s\n").commit_all("side");
    let (session, id) = open(&repo);
    let from_head = |commit: &str| {
        let repo = session.get(id).unwrap().repo;
        repo.head_distance(commit).unwrap()
    };
    let distance = |ahead, behind| Distance { ahead, behind };
    assert_eq!(from_head(&rev(&repo, "main")), distance(1, 1));
    assert_eq!(from_head(&rev(&repo, "main~1")), distance(1, 0));
    assert_eq!(from_head(&head(&repo)), distance(0, 0));
}

/// `local` is one commit behind its upstream, which rewrites a.txt and b.txt.
fn behind() -> (TestRepo, tempfile::TempDir) {
    let local = TestRepo::init();
    local
        .write("a.txt", "old\n")
        .write("b.txt", "old\n")
        .commit_all("base");
    local
        .write("a.txt", "new\n")
        .write("b.txt", "new\n")
        .commit_all("theirs");
    let origin = tempfile::tempdir().unwrap();
    let bare = origin.path().join("origin.git");
    local.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    local.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    local.git(&["fetch", "-q", "origin"]);
    local.git(&["branch", "-q", "--set-upstream-to=origin/main", "main"]);
    local.git(&["reset", "-q", "--hard", "HEAD~1"]);
    (local, origin)
}

#[test]
fn fast_forward_takes_the_files_along_keeps_edits_and_undoes() {
    let repo = tweaked();
    let tweak = head(&repo);
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    let base = head(&repo);
    repo.write("mine.txt", "edit\n");
    let (session, id) = open(&repo);

    session.fast_forward(id, &tweak).unwrap();
    assert_eq!(head(&repo), tweak);
    assert_eq!(read(&repo, "Horde/A.cs").unwrap(), "new\n");
    assert_eq!(repo.git(&["diff", "HEAD", "--name-only"]), "mine.txt\n");

    session.undo(id).unwrap();
    assert_eq!(head(&repo), base);
    assert_eq!(read(&repo, "Horde/A.cs").unwrap(), "old\n");
    assert_eq!(read(&repo, "mine.txt").unwrap(), "edit\n");

    repo.git(&["checkout", "-q", "-B", "side"]);
    repo.git(&["commit", "-q", "--allow-empty", "-m", "side"]);
    session.fast_forward(id, &tweak).unwrap_err();
    assert_eq!(read(&repo, "Horde/A.cs").unwrap(), "old\n");
}

/// Gives `path` the modification time `time`.
fn date(repo: &TestRepo, path: &str, time: std::time::SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(repo.path().join(path))
        .unwrap()
        .set_modified(time)
        .unwrap();
}

/// Same size, same second: only the content tells the two versions apart.
#[test]
fn undo_and_redo_put_back_files_written_in_the_same_second() {
    let repo = tweaked();
    let tweak = head(&repo);
    repo.git(&["config", "core.checkStat", "minimal"]);
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    let second = std::time::SystemTime::now() - std::time::Duration::from_secs(5);
    let same_second = |repo: &TestRepo| {
        for path in ["Horde/A.cs", "b.txt"] {
            date(repo, path, second);
        }
        repo.git(&["update-index", "-q", "--refresh"]);
        date(repo, ".git/index", second);
    };
    same_second(&repo);
    let (session, id) = open(&repo);

    session
        .write_destructive(id, "Switch", &paths(&["Horde/A.cs", "b.txt"]), |r, g| {
            r.reset(g, &tweak, ResetMode::Hard)?;
            same_second(&repo);
            Ok(())
        })
        .unwrap();

    session.undo(id).unwrap();
    assert_eq!(read(&repo, "Horde/A.cs").unwrap(), "old\n");
    assert_eq!(read(&repo, "b.txt").unwrap(), "old\n");
    for path in ["Horde/A.cs", "b.txt"] {
        date(&repo, path, second);
    }
    session.redo(id).unwrap();
    assert_eq!(head(&repo), tweak);
    assert_eq!(read(&repo, "Horde/A.cs").unwrap(), "new\n");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn an_entry_says_whether_it_moved_head() {
    use gitgud_core::remote::PullStrategy;

    let (local, _origin) = behind();
    let (session, id) = open(&local);
    session.pull(id, PullStrategy::Auto, false).unwrap();
    local.write("a.txt", "edit\n");
    session.discard(id, &paths(&["a.txt"])).unwrap();
    let log: Vec<_> = session.op_log(id).unwrap();
    let moved: Vec<_> = log
        .iter()
        .map(|e| (e.action.as_str(), e.moved_head))
        .collect();
    assert_eq!(
        moved,
        [("Discard a.txt", false), ("Pull origin/main", true)]
    );
}

#[cfg(windows)]
#[test]
fn a_pull_refuses_before_touching_anything_while_a_file_is_held_open() {
    use std::os::windows::fs::OpenOptionsExt;

    use gitgud_core::remote::{PullOutcome, PullStrategy};

    const FILE_SHARE_READ: u32 = 1;

    for (strategy, local_commit, done) in [
        (PullStrategy::Auto, false, PullOutcome::FastForwarded),
        (PullStrategy::Merge, true, PullOutcome::Merged),
        (PullStrategy::Rebase, true, PullOutcome::Rebased),
    ] {
        let (local, _origin) = behind();
        if local_commit {
            local.write("c.txt", "c\n").commit_all("mine");
        }
        let (session, id) = open(&local);
        let before = head(&local);
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(local.path().join("b.txt"))
            .unwrap();

        let refused = session.pull(id, strategy, false).unwrap_err();
        assert!(
            matches!(&refused, Error::Refused(m) if m.contains("can't pull") && m.contains("b.txt")),
            "{refused}"
        );
        assert_eq!(head(&local), before);
        assert_eq!(read(&local, "a.txt").unwrap(), "old\n");
        assert_eq!(local.git(&["status", "--porcelain"]), "");

        drop(held);
        assert_eq!(session.pull(id, strategy, false).unwrap().outcome, done);
        assert_eq!(read(&local, "b.txt").unwrap(), "new\n");
    }
}
