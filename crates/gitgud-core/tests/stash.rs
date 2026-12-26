use gitgud_core::branches::CheckoutOption;
use gitgud_core::graph::RefLabel;
use gitgud_core::ops::CommitOptions;
use gitgud_core::session::Session;
use gitgud_core::testing::{TestRepo, read, rev};

#[test]
fn a_stash_shows_the_same_entry_apply_acts_on_when_one_cant_be_read() {
    let repo = TestRepo::init();
    repo.write("a.txt", "base\n").commit_all("init");
    for name in ["oldest", "middle", "newest"] {
        repo.write("a.txt", &format!("{name}\n"));
        repo.git(&["stash", "push", "-q", "-m", name]);
    }
    // stash@{1}'s line names an object that isn't there.
    let log = repo.path().join(".git/logs/refs/stash");
    let text = std::fs::read_to_string(&log).unwrap();
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut parts: Vec<String> = lines[1].split(' ').map(str::to_owned).collect();
    parts[1] = "f".repeat(40);
    lines[1] = parts.join(" ");
    std::fs::write(&log, lines.join("\n") + "\n").unwrap();
    let r = gitgud_core::repo::open(repo.path()).unwrap();

    let listed: Vec<(usize, String)> = r
        .stashes()
        .unwrap()
        .into_iter()
        .map(|e| (e.index, e.message))
        .collect();
    assert_eq!(listed, [(0, "newest".into()), (2, "oldest".into())]);
    let detail = r.stash_detail(2).unwrap();
    assert!(detail.subject.contains("oldest"), "{}", detail.subject);
}

#[test]
fn stash_save_inspect_apply_pop_drop_and_undo_all() {
    let repo = TestRepo::init();
    repo.write("a.txt", "base\n").commit_all("init");
    repo.write("a.txt", "edited\n")
        .write("new.txt", "untracked\n");

    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;

    session.stash_save(id, Some("wip ui"), true).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "base\n");
    assert_eq!(read(&repo, "new.txt"), None);

    let open = session.get(id).unwrap();
    let stashes = open.repo.stashes().unwrap();
    assert_eq!(stashes.len(), 1);
    assert_eq!(stashes[0].message, "wip ui");
    assert_eq!(stashes[0].branch, "main");

    let detail = open.repo.stash_detail(0).unwrap();
    let names: Vec<_> = detail.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, ["a.txt", "new.txt"]);
    let diff = open.repo.stash_file_diff(0, "new.txt", false).unwrap();
    assert_eq!(diff.hunks[0].lines[0].text, "untracked");

    // Stash shows up as a graph row with a stash label.
    let rows = open.graph.rows(&open.repo, 0, 10).unwrap();
    let stash_row = rows.iter().find(|r| r.stash == Some(0)).unwrap();
    assert_eq!(stash_row.id, stashes[0].id);
    assert!(stash_row.labels.contains(&RefLabel::Stash {
        name: "stash@{0}".into()
    }));

    // Undo stash save -> working copy restored and stash removed.
    session.undo(id).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "edited\n");
    assert_eq!(read(&repo, "new.txt").unwrap(), "untracked\n");
    assert!(session.get(id).unwrap().repo.stashes().unwrap().is_empty());

    // Redo stash save -> stash back, worktree clean.
    session.redo(id).unwrap();
    assert_eq!(session.get(id).unwrap().repo.stashes().unwrap().len(), 1);
    assert_eq!(read(&repo, "a.txt").unwrap(), "base\n");

    // Apply, undo apply, then pop, undo pop, then drop, undo drop.
    let stash = rev(&repo, "stash");
    session.stash_apply(id, &stash).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "edited\n");
    assert_eq!(read(&repo, "new.txt").unwrap(), "untracked\n");
    session.undo(id).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "base\n");

    session.stash_pop(id, &stash).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "edited\n");
    assert!(session.get(id).unwrap().repo.stashes().unwrap().is_empty());

    session.undo(id).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "base\n");
    assert_eq!(session.get(id).unwrap().repo.stashes().unwrap().len(), 1);

    session.stash_drop(id, &stash).unwrap();
    assert!(session.get(id).unwrap().repo.stashes().unwrap().is_empty());
    session.undo(id).unwrap();
    assert_eq!(session.get(id).unwrap().repo.stashes().unwrap().len(), 1);
}

#[test]
fn stash_and_checkout_is_one_undo_and_puts_the_edits_back_when_the_switch_fails() {
    let repo = TestRepo::init();
    repo.write("a.txt", "base\n")
        .write("b.txt", "base\n")
        .commit_all("init");
    repo.git(&["checkout", "-q", "-b", "topic"]);
    repo.write("a.txt", "topic\n").commit_all("topic");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "edited\n")
        .write("b.txt", "staged\n")
        .write("new.txt", "untracked\n");
    repo.git(&["add", "b.txt"]);
    let before = repo.git(&["status", "--porcelain=v2"]);
    let switch = |branch: &str| CheckoutOption::Switch {
        branch: branch.into(),
    };

    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    assert!(session.checkout(id, "topic").is_err());

    session.stash_and_checkout(id, &switch("topic")).unwrap();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "topic");
    assert_eq!(read(&repo, "a.txt").unwrap(), "topic\n");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    let stashes = session.get(id).unwrap().repo.stashes().unwrap();
    assert_eq!(stashes.len(), 1);
    assert_eq!(stashes[0].branch, "main");
    assert_eq!(stashes[0].message, "before switching to topic");
    assert_eq!(stashes[0].left_for.as_deref(), Some("topic"));

    let undone = session.undo(id).unwrap();
    assert_eq!(undone.action, "Stash changes and check out topic");
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "main");
    assert_eq!(repo.git(&["status", "--porcelain=v2"]), before);
    assert!(session.get(id).unwrap().repo.stashes().unwrap().is_empty());

    // A worktree holds topic, so git refuses the switch after the stash.
    let held = tempfile::tempdir().unwrap();
    let path = held.path().join("wt");
    repo.git(&["worktree", "add", "-q", path.to_str().unwrap(), "topic"]);
    session
        .stash_and_checkout(id, &switch("topic"))
        .unwrap_err();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "main");
    assert_eq!(repo.git(&["status", "--porcelain=v2"]), before);
    assert!(session.get(id).unwrap().repo.stashes().unwrap().is_empty());
}

#[test]
fn a_stash_of_yours_worded_like_stash_and_switch_is_still_yours() {
    let repo = TestRepo::init();
    repo.write("a.txt", "base\n").commit_all("init");
    repo.write("a.txt", "edited\n");
    repo.git(&["stash", "push", "-q", "-m", "before switching to topic"]);

    let stashes = gitgud_core::repo::open(repo.path())
        .unwrap()
        .stashes()
        .unwrap();
    assert_eq!(stashes[0].message, "before switching to topic");
    assert_eq!(stashes[0].left_for, None);
}

/// Unity can write the `.meta` while the stash waits for another write to end.
#[test]
fn a_stash_that_waits_for_a_write_takes_the_meta_changed_meanwhile() {
    let repo = TestRepo::init();
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.1f1\n",
    )
    .write("Assets/a.txt", "base\n")
    .write("Assets/a.txt.meta", "base\n")
    .write("other.txt", "base\n")
    .commit_all("init");
    repo.write("Assets/a.txt", "edited\n")
        .write("other.txt", "edited\n");
    repo.git(&["add", "other.txt"]);
    repo.write(
        ".git/hooks/pre-commit",
        "#!/bin/sh\ntouch .git/hook-started\nsleep 1\necho edited > Assets/a.txt.meta\n",
    );
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;

    std::thread::scope(|s| {
        s.spawn(|| {
            session
                .commit_with(id, "other", CommitOptions::default())
                .unwrap();
        });
        let since = std::time::Instant::now();
        while !repo.path().join(".git/hook-started").exists() {
            assert!(since.elapsed().as_secs() < 20, "the hook never started");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        session
            .stash_files(id, None, &["Assets/a.txt".into()])
            .unwrap();
    });

    assert_eq!(read(&repo, "Assets/a.txt").unwrap(), "base\n");
    assert_eq!(read(&repo, "Assets/a.txt.meta").unwrap(), "base\n");
}

#[test]
fn stashing_one_file_takes_its_meta_and_leaves_the_rest_as_it_was() {
    let repo = TestRepo::init();
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.1f1\n",
    )
    .write("Assets/a.txt", "base\n")
    .write("Assets/a.txt.meta", "base\n")
    .write("Assets/b.txt", "base\n")
    .commit_all("init");
    repo.write("Assets/a.txt", "edited\n")
        .write("Assets/a.txt.meta", "edited\n")
        .write("Assets/b.txt", "edited\n")
        .write("Assets/new.txt", "untracked\n");
    repo.git(&["add", "Assets/b.txt"]);

    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session
        .stash_files(id, None, &["Assets/a.txt".into()])
        .unwrap();
    assert_eq!(read(&repo, "Assets/a.txt").unwrap(), "base\n");
    assert_eq!(read(&repo, "Assets/a.txt.meta").unwrap(), "base\n");
    assert_eq!(read(&repo, "Assets/new.txt").unwrap(), "untracked\n");
    assert_eq!(
        repo.git(&["diff", "--cached", "--name-only"]),
        "Assets/b.txt\n"
    );
    let detail = session.get(id).unwrap().repo.stash_detail(0).unwrap();
    let names: Vec<_> = detail.files.iter().map(|f| f.path.as_str()).collect();
    assert!(names.contains(&"Assets/a.txt"), "{names:?}");
    assert!(!names.contains(&"Assets/new.txt"), "{names:?}");

    session.undo(id).unwrap();
    assert_eq!(read(&repo, "Assets/a.txt").unwrap(), "edited\n");
    assert!(session.get(id).unwrap().repo.stashes().unwrap().is_empty());

    session
        .stash_files(id, Some("later"), &["Assets/new.txt".into()])
        .unwrap();
    assert_eq!(read(&repo, "Assets/new.txt"), None);
    assert_eq!(read(&repo, "Assets/a.txt").unwrap(), "edited\n");
}

#[test]
fn a_stash_is_popped_or_dropped_by_what_it_is_not_by_its_place() {
    let repo = TestRepo::init();
    repo.write("a.txt", "base\n").commit_all("init");
    repo.write("a.txt", "mine\n");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session.stash_save(id, Some("mine"), false).unwrap();
    let mine = rev(&repo, "stash");
    repo.write("a.txt", "newer\n");
    repo.git(&["stash", "push", "-q", "-m", "from a terminal"]);

    session.stash_pop(id, &mine).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "mine\n");
    assert!(session.stash_drop(id, &mine).is_err(), "it's gone");
    assert_eq!(repo.git(&["stash", "list"]).lines().count(), 1);
}

#[test]
fn stashing_one_file_leaves_what_else_is_staged_out_of_the_stash() {
    let repo = TestRepo::init();
    repo.write("a.txt", "base\n")
        .write("b.txt", "base\n")
        .commit_all("init");
    repo.write("a.txt", "edited\n")
        .write("b.txt", "edited\n")
        .write("added.txt", "new\n");
    repo.git(&["add", "."]);
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session.stash_files(id, None, &["a.txt".into()]).unwrap();

    let detail = session.get(id).unwrap().repo.stash_detail(0).unwrap();
    let names: Vec<_> = detail.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, ["a.txt"]);
    assert_eq!(
        repo.git(&["status", "--porcelain"]),
        "A  added.txt\nM  b.txt\n"
    );
    session.stash_pop(id, &rev(&repo, "stash")).unwrap();
    assert_eq!(read(&repo, "a.txt").unwrap(), "edited\n");
    assert_eq!(
        repo.git(&["diff", "--cached", "--name-only"]),
        "added.txt\nb.txt\n"
    );
}

#[test]
fn a_stash_that_saved_nothing_says_so() {
    let sub = TestRepo::init();
    sub.write("s.txt", "1\n").commit_all("sub");
    let repo = TestRepo::init();
    repo.write("a.txt", "base\n").commit_all("init");
    repo.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        sub.path().to_str().unwrap(),
        "sub",
    ]);
    repo.commit_all("add sub");
    repo.write("sub/s.txt", "edited\n");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    assert!(session.stash_save(id, None, false).is_err());
    assert_eq!(repo.git(&["stash", "list"]), "");
}

#[test]
fn undoing_an_apply_cleans_the_file_it_followed_through_a_rename() {
    let repo = TestRepo::init();
    let lines: String = (0..20).map(|n| format!("line {n}\n")).collect();
    repo.write("old.txt", &lines).commit_all("init");
    repo.write("old.txt", &lines.replace("line 3\n", "stashed\n"));
    repo.git(&["stash", "push", "-q"]);
    repo.git(&["mv", "old.txt", "new.txt"]);
    repo.commit_all("rename");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session.stash_apply(id, &rev(&repo, "stash")).unwrap();
    assert!(read(&repo, "new.txt").unwrap().contains("stashed"));
    session.undo(id).unwrap();
    assert_eq!(read(&repo, "new.txt").unwrap(), lines);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn ignoring_is_undoable() {
    let repo = TestRepo::init();
    repo.write("a.txt", "x").commit_all("init");
    repo.write("notes.txt", "x");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session
        .ignore(id, "notes.txt", gitgud_core::ignore::IgnoreScope::File)
        .unwrap();
    assert_eq!(read(&repo, ".gitignore").unwrap(), "/notes.txt\n");
    session.undo(id).unwrap();
    assert_eq!(read(&repo, ".gitignore"), None);
}

#[test]
fn stash_apply_does_not_swallow_failure_when_conflict_was_pre_existing() {
    let repo = TestRepo::init();
    repo.write("a.txt", "base\n").commit_all("init");
    repo.write("a.txt", "stashed\n");
    repo.git(&["stash", "push", "-q"]);

    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("a.txt", "theirs\n").commit_all("theirs");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "ours\n").commit_all("ours");
    assert!(!repo.git_ok(&["merge", "-q", "other"]));

    let r = gitgud_core::repo::open(repo.path()).unwrap();
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    assert!(r.stash_apply(&git, 0).is_err());
}
