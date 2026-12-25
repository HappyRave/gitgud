//! What the op log keeps when gitgud dies in the middle of an action, or runs twice.

use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use gitgud_core::cli::GitCli;
use gitgud_core::oplog::OpLog;
use gitgud_core::repo::{self, Error};
use gitgud_core::session::Session;
use gitgud_core::testing::{TestRepo, head, read};

const REPO: &str = "GITGUD_TEST_DIES_IN";
const DISCARDS: &str = "GITGUD_TEST_DISCARDS_FIRST";

fn git() -> GitCli {
    GitCli::new(&gitgud_core::git::locate().unwrap())
}

fn a_txt(repo: &TestRepo) -> String {
    read(repo, "a.txt").unwrap()
}

fn edited() -> TestRepo {
    let repo = TestRepo::init();
    repo.write("a.txt", "committed\n").commit_all("init");
    repo.write("a.txt", "precious edit\n");
    repo
}

/// Runs only in the process [`die`] starts.
#[test]
fn dies_in_the_middle_of_a_discard() {
    let Some(root) = std::env::var_os(REPO) else {
        return;
    };
    let repo = repo::open(Path::new(&root)).unwrap();
    let paths = ["a.txt".to_owned()];
    let died: Result<(), Error> =
        OpLog::for_repo(&repo).record_destructive(&repo, &git(), "Discard a.txt", &paths, || {
            if std::env::var_os(DISCARDS).is_some() {
                std::fs::write(repo.root().join("a.txt"), "committed\n").unwrap();
            }
            std::process::exit(3)
        });
    unreachable!("{died:?}");
}

/// Starts a discard of `a.txt` in another process, which ends halfway through it.
fn die(repo: &TestRepo, discards_first: bool) {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "dies_in_the_middle_of_a_discard"])
        .env(REPO, repo.path());
    if discards_first {
        child.env(DISCARDS, "1");
    }
    assert_eq!(child.output().unwrap().status.code(), Some(3));
}

#[test]
fn a_discard_gitgud_died_in_can_be_undone() {
    let repo = edited();
    die(&repo, true);
    assert_eq!(a_txt(&repo), "committed\n");

    let session = Session::default();
    let opened = session.open(repo.path()).unwrap();
    assert_eq!(
        opened.state.unwrap().undo.as_deref(),
        Some("Discard a.txt (interrupted)")
    );
    session.undo(opened.id).unwrap();
    assert_eq!(a_txt(&repo), "precious edit\n");
}

#[test]
fn an_action_gitgud_died_in_before_it_changed_anything_leaves_no_entry() {
    let repo = edited();
    die(&repo, false);

    let opened = Session::default().open(repo.path()).unwrap();
    assert_eq!(opened.state.unwrap().undo, None);
    assert_eq!(a_txt(&repo), "precious edit\n");
}

#[test]
fn a_write_in_a_repo_already_open_records_the_interrupted_one_first() {
    let repo = edited();
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    die(&repo, true);

    repo.write("b.txt", "b\n");
    session
        .write(id, "Stage b.txt", |r, g| r.stage(g, &["b.txt".to_owned()]))
        .unwrap();
    session.undo(id).unwrap();
    session.undo(id).unwrap();
    assert_eq!(a_txt(&repo), "precious edit\n");
}

#[test]
fn an_undo_gitgud_died_in_doesnt_block_the_log() {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n").commit_all("init");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    repo.write("a.txt", "2\n");
    session
        .write(id, "Stage a.txt", |r, g| r.stage(g, &["a.txt".to_owned()]))
        .unwrap();
    let first = head(&repo);
    session
        .write(id, "Commit \"two\"", |r, g| r.commit(g, "two"))
        .unwrap();
    let second = head(&repo);

    // The op log as it is while the undo moves the refs, put back once it's over.
    let log = repo.path().join(".git/gitgud/oplog");
    let saved = tempfile::tempdir().unwrap();
    let to = saved.path().to_string_lossy().replace('\\', "/");
    repo.write(
        ".git/hooks/reference-transaction",
        &format!("#!/bin/sh\ncp .git/gitgud/oplog/* .git/index.lock '{to}'\n"),
    );
    session.undo(id).unwrap();
    std::fs::remove_file(repo.path().join(".git/hooks/reference-transaction")).unwrap();
    assert_eq!(head(&repo), first);
    std::fs::remove_dir_all(&log).unwrap();
    std::fs::create_dir(&log).unwrap();
    for file in std::fs::read_dir(saved.path()).unwrap().flatten() {
        std::fs::copy(file.path(), log.join(file.file_name())).unwrap();
    }
    let lock = saved.path().join("index.lock");
    std::fs::copy(lock, repo.path().join(".git/index.lock")).unwrap();

    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session.undo(id).unwrap();
    assert_eq!(head(&repo), second, "the interrupted undo is taken back");
    session.undo(id).unwrap();
    assert_eq!(head(&repo), first, "and can be done again");
}

#[test]
fn two_gitguds_writing_in_one_repo_both_keep_their_entries() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("init");
    let (started, a_started) = mpsc::channel();
    let (done, b_done) = mpsc::channel();
    let root = repo.path();
    let branch = |action: &str, name: &str, wait: &dyn Fn()| {
        let opened = repo::open(root).unwrap();
        OpLog::for_repo(&opened)
            .record(&opened, &git(), action, || {
                wait();
                git()
                    .run(opened.root(), &["branch", name], None)
                    .map(|_| ())
            })
            .unwrap();
    };
    std::thread::scope(|s| {
        s.spawn(move || {
            branch("A", "a", &|| {
                started.send(()).unwrap();
                // B can't finish first unless nothing keeps it out.
                let _ = b_done.recv_timeout(Duration::from_millis(1500));
            });
        });
        a_started.recv().unwrap();
        branch("B", "b", &|| {});
        let _ = done.send(());
    });

    let log = OpLog::for_repo(&repo::open(repo.path()).unwrap());
    let actions: Vec<String> = log
        .entries()
        .unwrap()
        .into_iter()
        .map(|e| e.action)
        .collect();
    assert_eq!(actions, ["A", "B"]);
}
