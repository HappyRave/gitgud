//! Every action that rewrites files ends where plain git ends, or changes nothing at all.

use std::collections::BTreeMap;
use std::path::Path;

use gitgud_core::branches::CheckoutOption;
use gitgud_core::history::Action;
use gitgud_core::merge::Side;
use gitgud_core::ops::ResetMode;
use gitgud_core::rebase::RebaseStep;
use gitgud_core::remote::PullStrategy;
use gitgud_core::repo::Error;
use gitgud_core::sequencer::SequencerStep;
use gitgud_core::session::{Opened, Session};
use gitgud_core::testing::{TestRepo, rev};
use gitgud_core::worktree::HunkHeader;

const FILES: [&str; 5] = ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"];

struct Case {
    name: &'static str,
    /// On top of [`base`], what the action starts from.
    setup: fn(&TestRepo),
    gitgud: fn(&Session, u32, &TestRepo) -> Result<Opened, Error>,
    git: fn(&TestRepo),
    /// The content the action writes in [`FILES`].
    writes: &'static str,
}

/// `main` has a commit of its own on top of "base", where `behind` still is; `other` is a
/// teammate's: every file "new", one more, one less.
fn base() -> TestRepo {
    let repo = TestRepo::init();
    set_all(&repo, "old\n");
    repo.write("gone.txt", "g\n")
        .write("notes.txt", "1\n")
        .commit_all("base");
    repo.git(&["branch", "behind"]);
    repo.git(&["checkout", "-q", "-b", "other"]);
    set_all(&repo, "new\n");
    repo.write("dir/added.txt", "x\n").remove("gone.txt");
    repo.commit_all("theirs");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("mine.txt", "m\n").commit_all("mine");
    repo
}

fn set_all(repo: &TestRepo, text: &str) {
    for path in FILES {
        repo.write(path, text);
    }
}

fn all() -> Vec<String> {
    FILES.iter().map(|p| (*p).to_owned()).collect()
}

fn dirty(repo: &TestRepo) {
    set_all(repo, "mine\n");
}

fn stashed(repo: &TestRepo) {
    dirty(repo);
    repo.git(&["stash", "push", "-q"]);
}

fn stash_id(repo: &TestRepo) -> String {
    rev(repo, "stash@{0}")
}

fn on(repo: &TestRepo, branch: &str) {
    repo.git(&["checkout", "-q", branch]);
}

/// `branch` pulls from an origin where it is at `other`.
fn tracks_other(repo: &TestRepo, branch: &str) {
    let origin = repo.path().join(".git/origin.git");
    let origin = origin.to_str().unwrap();
    repo.git(&["init", "-q", "--bare", origin]);
    repo.git(&["remote", "add", "origin", origin]);
    let to = format!("other:refs/heads/{branch}");
    repo.git(&["push", "-q", "origin", &to]);
    let upstream = format!("--set-upstream-to=origin/{branch}");
    repo.git(&["branch", "-q", &upstream, branch]);
}

fn pull(session: &Session, id: u32, strategy: PullStrategy) -> Result<Opened, Error> {
    session.pull(id, strategy, false).map(|p| p.opened)
}

/// `main` and `other` clash on notes.txt only.
fn clash(repo: &TestRepo) {
    on(repo, "other");
    repo.write("notes.txt", "theirs\n").commit_all("their note");
    on(repo, "main");
    repo.write("notes.txt", "mine\n").commit_all("my note");
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "switch",
            setup: |_| {},
            gitgud: |s, id, _| s.checkout(id, "other"),
            git: |r| on(r, "other"),
            writes: "new",
        },
        Case {
            name: "detach",
            setup: |_| {},
            gitgud: |s, id, r| {
                let commit = rev(r, "other");
                s.checkout_option(id, &CheckoutOption::Detach { commit })
            },
            git: |r| drop(r.git(&["checkout", "-q", "--detach", "other"])),
            writes: "new",
        },
        Case {
            name: "create a branch elsewhere and switch",
            setup: |_| {},
            gitgud: |s, id, _| s.create_branch(id, "fresh", Some("other"), true),
            git: |r| drop(r.git(&["checkout", "-q", "--no-track", "-b", "fresh", "other"])),
            writes: "new",
        },
        Case {
            name: "switch and fast-forward",
            setup: |_| {},
            gitgud: |s, id, _| {
                let (branch, remote) = ("behind".into(), "other".into());
                s.checkout_option(id, &CheckoutOption::FastForward { branch, remote })
            },
            git: |r| {
                on(r, "behind");
                r.git(&["merge", "-q", "--ff-only", "other"]);
            },
            writes: "new",
        },
        Case {
            name: "stash and switch",
            setup: |r| {
                r.write("mine.txt", "edit\n").write("scratch.txt", "s\n");
                r.git(&["add", "mine.txt"]);
            },
            gitgud: |s, id, _| {
                let branch = "other".into();
                s.stash_and_checkout(id, &CheckoutOption::Switch { branch })
            },
            git: |r| {
                r.git(&["stash", "push", "-q", "-u"]);
                on(r, "other");
            },
            writes: "new",
        },
        Case {
            name: "merge",
            setup: |_| {},
            gitgud: |s, id, _| s.merge(id, "other"),
            git: |r| drop(r.git(&["merge", "-q", "--no-edit", "other"])),
            writes: "new",
        },
        Case {
            name: "fast-forward",
            setup: |r| on(r, "behind"),
            gitgud: |s, id, r| s.fast_forward(id, &rev(r, "other")),
            git: |r| drop(r.git(&["merge", "-q", "--ff-only", "other"])),
            writes: "new",
        },
        Case {
            name: "pull, fast-forward",
            setup: |r| {
                on(r, "behind");
                tracks_other(r, "behind");
            },
            gitgud: |s, id, _| pull(s, id, PullStrategy::Auto),
            git: |r| drop(r.git(&["pull", "-q", "--ff-only"])),
            writes: "new",
        },
        Case {
            name: "pull, merge",
            setup: |r| tracks_other(r, "main"),
            gitgud: |s, id, _| pull(s, id, PullStrategy::Merge),
            // git pull would name the origin's folder in the message, another one in each repo.
            git: |r| {
                r.git(&["fetch", "-q"]);
                r.git(&["merge", "-q", "--no-edit", "origin/main"]);
            },
            writes: "new",
        },
        Case {
            name: "pull, rebase",
            setup: |r| tracks_other(r, "main"),
            gitgud: |s, id, _| pull(s, id, PullStrategy::Rebase),
            git: |r| drop(r.git(&["pull", "-q", "--rebase"])),
            writes: "new",
        },
        Case {
            name: "restack",
            setup: |r| {
                r.git(&["merge", "-q", "--no-edit", "other"]);
                r.git(&["checkout", "-q", "-b", "lower", "behind"]);
                r.write("lower.txt", "l\n").commit_all("lower");
                r.git(&["checkout", "-q", "-b", "top"]);
                r.write("top.txt", "t\n").commit_all("top");
            },
            gitgud: |s, id, _| s.restack(id, "top", "main"),
            git: |r| drop(r.git(&["rebase", "-q", "--update-refs", "main"])),
            writes: "new",
        },
        Case {
            name: "rebase",
            setup: |_| {},
            gitgud: |s, id, _| s.rebase(id, "other"),
            git: |r| drop(r.git(&["rebase", "-q", "other"])),
            writes: "new",
        },
        Case {
            name: "drop a commit",
            setup: |r| {
                on(r, "other");
                r.write("notes.txt", "2\n").commit_all("note");
            },
            gitgud: |s, id, r| s.quick_edit(id, &rev(r, "HEAD~1"), Action::Drop),
            git: |r| drop(r.git(&["rebase", "-q", "--onto", "HEAD~2", "HEAD~1"])),
            writes: "old",
        },
        Case {
            name: "cherry-pick",
            setup: |_| {},
            gitgud: |s, id, r| s.cherry_pick(id, &rev(r, "other")),
            git: |r| drop(r.git(&["cherry-pick", "other"])),
            writes: "new",
        },
        Case {
            name: "revert",
            setup: |r| on(r, "other"),
            gitgud: |s, id, r| s.revert_commit(id, &rev(r, "HEAD")),
            git: |r| drop(r.git(&["revert", "--no-edit", "HEAD"])),
            writes: "old",
        },
        Case {
            name: "hard reset",
            setup: |r| {
                r.write("a.txt", "mine\n");
            },
            gitgud: |s, id, _| s.reset(id, "other", ResetMode::Hard),
            git: |r| drop(r.git(&["reset", "-q", "--hard", "other"])),
            writes: "new",
        },
        Case {
            name: "take a version",
            setup: |_| {},
            gitgud: |s, id, _| s.take_version(id, "other", "c.txt"),
            git: |r| drop(r.git(&["checkout", "-q", "other", "--", "c.txt"])),
            writes: "new",
        },
        Case {
            name: "discard",
            setup: dirty,
            gitgud: |s, id, _| s.discard(id, &all()),
            git: |r| drop(r.git(&["checkout", "-q", "--", "."])),
            writes: "old",
        },
        Case {
            name: "discard a hunk",
            setup: |r| {
                r.write("c.txt", "mine\n").write("d.txt", "mine\n");
            },
            gitgud: |s, id, _| {
                let hunk = HunkHeader {
                    old_start: 1,
                    old_lines: 1,
                    new_start: 1,
                    new_lines: 1,
                };
                s.discard_hunk(id, "c.txt", hunk)
            },
            git: |r| drop(r.git(&["checkout", "-q", "--", "c.txt"])),
            writes: "old",
        },
        Case {
            name: "stash",
            setup: dirty,
            gitgud: |s, id, _| s.stash_save(id, None, false),
            git: |r| drop(r.git(&["stash", "push", "-q"])),
            writes: "old",
        },
        Case {
            name: "stash some files",
            setup: |r| {
                dirty(r);
                r.write("mine.txt", "edit\n");
                r.git(&["add", "mine.txt"]);
            },
            gitgud: |s, id, _| s.stash_files(id, None, &all()),
            // git would stash mine.txt too, for being staged.
            git: |r| {
                r.git(&["reset", "-q", "mine.txt"]);
                let mut args = vec!["stash", "push", "-q", "--"];
                args.extend(FILES);
                r.git(&args);
                r.git(&["add", "mine.txt"]);
            },
            writes: "old",
        },
        Case {
            name: "apply a stash",
            setup: stashed,
            gitgud: |s, id, r| s.stash_apply(id, &stash_id(r)),
            git: |r| drop(r.git(&["stash", "apply", "-q"])),
            writes: "mine",
        },
        Case {
            name: "pop a stash",
            setup: stashed,
            gitgud: |s, id, r| s.stash_pop(id, &stash_id(r)),
            git: |r| drop(r.git(&["stash", "pop", "-q"])),
            writes: "mine",
        },
        Case {
            name: "abort a merge",
            setup: |r| {
                clash(r);
                assert!(!r.git_ok(&["merge", "-q", "other"]));
            },
            gitgud: |s, id, _| s.merge_abort(id),
            git: |r| drop(r.git(&["merge", "--abort"])),
            writes: "old",
        },
        Case {
            name: "abort a rebase",
            setup: |r| {
                clash(r);
                assert!(!r.git_ok(&["rebase", "-q", "other"]));
            },
            gitgud: |s, id, _| s.rebase_step(id, RebaseStep::Abort),
            git: |r| drop(r.git(&["rebase", "--abort"])),
            writes: "old",
        },
        Case {
            name: "abort a cherry-pick",
            setup: |r| {
                clash(r);
                on(r, "other");
                r.git(&["reset", "-q", "--soft", "HEAD~2"]);
                r.commit_all("theirs in one");
                on(r, "main");
                assert!(!r.git_ok(&["cherry-pick", "other"]));
            },
            gitgud: |s, id, _| s.sequencer_step(id, SequencerStep::Abort),
            git: |r| drop(r.git(&["cherry-pick", "--abort"])),
            writes: "old",
        },
        Case {
            name: "abort a revert",
            setup: |r| {
                dirty(r);
                r.commit_all("all mine");
                r.write("c.txt", "newer\n").commit_all("newer c");
                assert!(!r.git_ok(&["revert", "--no-edit", "HEAD~1"]));
            },
            gitgud: |s, id, _| s.sequencer_step(id, SequencerStep::Abort),
            git: |r| drop(r.git(&["revert", "--abort"])),
            writes: "newer",
        },
        Case {
            name: "keep theirs",
            setup: |r| {
                on(r, "other");
                r.write("c.txt", "theirs\n").commit_all("their c");
                on(r, "main");
                r.write("c.txt", "yours\n").commit_all("my c");
                assert!(!r.git_ok(&["merge", "-q", "other"]));
            },
            gitgud: |s, id, _| s.resolve_side(id, "c.txt", Side::Theirs),
            git: |r| {
                r.git(&["checkout", "-q", "--theirs", "--", "c.txt"]);
                r.git(&["add", "c.txt"]);
            },
            writes: "theirs",
        },
    ]
}

/// Everything in the repo a user can lose or commit by mistake.
#[derive(Debug, PartialEq, Eq)]
struct Look {
    head: String,
    refs: String,
    log: String,
    index: String,
    stashes: usize,
    in_progress: Vec<&'static str>,
    files: BTreeMap<String, String>,
}

/// `ids`: with the commits' ids, which differ between two repos doing the same thing.
fn look(repo: &TestRepo, ids: bool) -> Look {
    let format = if ids {
        "%(refname) %(objectname)"
    } else {
        "%(refname) %(tree) %(subject)"
    };
    let git_dir = repo.path().join(".git");
    let head = std::fs::read_to_string(git_dir.join("HEAD")).unwrap();
    let mut files = BTreeMap::new();
    collect(repo.path(), repo.path(), &mut files);
    Look {
        head: if ids || head.starts_with("ref:") {
            head
        } else {
            "detached".into()
        },
        refs: repo.git(&[
            "for-each-ref",
            &format!("--format={format}"),
            "refs/heads",
            "refs/tags",
        ]),
        log: repo.git(&["log", "--format=%T %s"]),
        index: repo.git(&["ls-files", "-s"]),
        stashes: repo.git(&["stash", "list"]).lines().count(),
        in_progress: [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
        ]
        .into_iter()
        .filter(|name| git_dir.join(name).exists())
        .collect(),
        files,
    }
}

fn collect(root: &Path, dir: &Path, files: &mut BTreeMap<String, String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path != root.join(".git") {
                collect(root, &path, files);
            }
        } else {
            let name = path.strip_prefix(root).unwrap().to_string_lossy();
            let text = String::from_utf8(std::fs::read(&path).unwrap()).unwrap();
            files.insert(name.replace('\\', "/"), text);
        }
    }
}

fn start(case: &Case, base: &Path) -> (TestRepo, Session, u32) {
    let repo = TestRepo::copy_of(base);
    (case.setup)(&repo);
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    (repo, session, id)
}

/// What plain git leaves.
fn by_git(case: &Case, base: &Path) -> Look {
    let repo = TestRepo::copy_of(base);
    (case.setup)(&repo);
    (case.git)(&repo);
    look(&repo, false)
}

/// Runs `check` on every case at once, given a [`base`] to copy, and reports all that fail.
fn each_case(check: impl Fn(&Case, &Path) -> Result<(), String> + Sync) {
    let base = base();
    let base = base.path();
    let failures: Vec<String> = std::thread::scope(|scope| {
        let cases = cases();
        let check = &check;
        let running: Vec<_> = cases
            .into_iter()
            .map(|case| {
                let name = case.name;
                (name, scope.spawn(move || check(&case, base)))
            })
            .collect();
        running
            .into_iter()
            .filter_map(|(name, run)| match run.join() {
                Ok(Ok(())) => None,
                Ok(Err(why)) => Some(format!("{name}: {why}")),
                Err(_) => Some(format!("{name}: panicked")),
            })
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

fn same(now: &Look, wanted: &Look, when: &str) -> Result<(), String> {
    if now == wanted {
        Ok(())
    } else {
        Err(format!("{when}\n   is {now:?}\n want {wanted:?}"))
    }
}

#[test]
fn each_action_leaves_what_git_leaves_and_undoes() {
    each_case(|case, base| {
        let (repo, session, id) = start(case, base);
        let before = look(&repo, true);
        (case.gitgud)(&session, id, &repo).map_err(|e| e.to_string())?;
        same(
            &look(&repo, false),
            &by_git(case, base),
            "not what git does",
        )?;
        session.undo(id).map_err(|e| e.to_string())?;
        same(&look(&repo, true), &before, "not undone")
    });
}

/// Others may still read the file.
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 1;

/// Has `path` open, as Unity, an editor or a virus scanner would, until dropped.
#[cfg(windows)]
fn hold(repo: &TestRepo, path: &str, share: u32) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;

    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(share)
        .open(repo.path().join(path))
        .unwrap()
}

#[cfg(windows)]
#[test]
fn a_file_held_open_leaves_everything_as_it_was() {
    // One file the action rewrites, then the one the teammate deleted where it's there to delete.
    each_case(|case, base| {
        let done = by_git(case, base);
        holding(case, base, &done, "c.txt")?;
        holding(case, base, &done, "gone.txt")
    });

    fn holding(case: &Case, base: &Path, done: &Look, path: &str) -> Result<(), String> {
        let (repo, session, id) = start(case, base);
        let before = look(&repo, true);
        let deletes = before.files.contains_key(path) && !done.files.contains_key(path);
        if path == "gone.txt" && !deletes {
            return Ok(());
        }
        let held = hold(&repo, path, FILE_SHARE_READ);
        let Err(error) = (case.gitgud)(&session, id, &repo) else {
            return Err(format!("went through {path}, which it couldn't write"));
        };
        same(
            &look(&repo, true),
            &before,
            &format!("{path} held, half done ({error})"),
        )?;
        drop(held);
        (case.gitgud)(&session, id, &repo).map_err(|e| format!("the retry failed: {e}"))?;
        same(&look(&repo, false), done, "the retry isn't git's")
    }
}

/// The skip itself worked: the rebase waits at the next commit, which another skip must not drop.
#[cfg(windows)]
#[test]
fn skipping_again_after_a_held_file_loses_no_commit() {
    let repo = base();
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.write("notes.txt", "theirs\n").commit_all("their note");
    on(&repo, "main");
    repo.write("notes.txt", "mine\n").commit_all("my note");
    repo.write("c.txt", "mine\n").commit_all("my c");
    repo.write("d.txt", "mine\n").commit_all("my d");
    assert!(!repo.git_ok(&["rebase", "-q", "side"]));
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;

    let held = hold(&repo, "c.txt", FILE_SHARE_READ);
    session.rebase_step(id, RebaseStep::Skip).unwrap_err();
    drop(held);
    session.rebase_step(id, RebaseStep::Skip).unwrap();

    let log = repo.git(&["log", "--format=%s", "-3"]);
    assert_eq!(log, "my d\nmy c\ntheir note\n");
    assert_eq!(repo.git(&["branch", "--show-current"]), "main\n");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[cfg(windows)]
#[test]
fn a_skip_git_refuses_says_so() {
    let repo = base();
    repo.write("c.txt", "mine\n").commit_all("my c");
    assert!(!repo.git_ok(&["rebase", "-q", "other"]));
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let before = look(&repo, true);
    let _held = hold(&repo, "c.txt", FILE_SHARE_READ);
    let skipped = session.rebase_step(id, RebaseStep::Skip);
    assert_eq!(look(&repo, true), before);
    let error = skipped.map(drop).unwrap_err().to_string();
    assert!(error.contains("c.txt"), "{error}");
}

/// git exits 0 with only a warning when it can't delete a file it added.
#[cfg(windows)]
#[test]
fn giving_up_with_a_file_that_cannot_be_deleted_says_so() {
    type Setup = fn(&TestRepo);
    type GiveUp = fn(&Session, u32) -> Result<Opened, Error>;
    let merging: Setup = |r| {
        clash(r);
        assert!(!r.git_ok(&["merge", "-q", "other"]));
    };
    let picking: Setup = |r| {
        clash(r);
        on(r, "other");
        r.git(&["reset", "-q", "--soft", "HEAD~2"]);
        r.commit_all("theirs in one");
        on(r, "main");
        assert!(!r.git_ok(&["cherry-pick", "other"]));
    };
    let reverting: Setup = |r| {
        on(r, "other");
        r.write("c.txt", "newer\n").commit_all("newer c");
        assert!(!r.git_ok(&["revert", "--no-edit", "HEAD~1"]));
    };
    let rebasing: Setup = |r| {
        clash(r);
        assert!(!r.git_ok(&["rebase", "-q", "other"]));
    };
    let rebasing_an_added_file: Setup = |r| {
        r.write("c.txt", "mine\n").write("extra.txt", "mine\n");
        r.commit_all("mine too");
        assert!(!r.git_ok(&["rebase", "-q", "other"]));
    };
    let abort_merge: GiveUp = |s, id| s.merge_abort(id);
    let abort_step: GiveUp = |s, id| s.sequencer_step(id, SequencerStep::Abort);
    let abort_rebase: GiveUp = |s, id| s.rebase_step(id, RebaseStep::Abort);
    let skip: GiveUp = |s, id| s.rebase_step(id, RebaseStep::Skip);

    for (name, setup, give_up, path) in [
        ("merge", merging, abort_merge, "dir/added.txt"),
        ("cherry-pick", picking, abort_step, "dir/added.txt"),
        ("revert", reverting, abort_step, "gone.txt"),
        ("rebase", rebasing, abort_rebase, "dir/added.txt"),
        ("skip", rebasing_an_added_file, skip, "extra.txt"),
    ] {
        let repo = base();
        setup(&repo);
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let before = look(&repo, true);
        let held = hold(&repo, path, FILE_SHARE_READ);
        let Err(error) = give_up(&session, id) else {
            let left = repo.git(&["status", "--short"]);
            panic!("{name}: left behind:\n{left}");
        };
        assert!(error.to_string().contains(path), "{name}: {error}");
        assert_eq!(look(&repo, true), before, "{name}");
        drop(held);
        give_up(&session, id).unwrap();
        assert_eq!(repo.git(&["status", "--porcelain"]), "", "{name}");
    }
}

/// What git leaves on purpose isn't a file it couldn't delete.
#[test]
fn an_abort_goes_through_with_what_git_leaves_there() {
    let untracked_since: fn(&TestRepo) = |r| {
        r.git(&["rm", "-q", "--cached", "dir/added.txt"]);
    };
    let nothing: fn(&TestRepo) = |_| {};
    let submodule: fn(&TestRepo) = |r| {
        let inside = r.path().join("dir/lib");
        let inside = inside.to_str().unwrap();
        r.git(&["init", "-q", inside]);
        r.git(&["-C", inside, "config", "user.name", "gitgud tests"]);
        r.git(&["-C", inside, "config", "user.email", "tests@gitgud.invalid"]);
        r.git(&["-C", inside, "commit", "-q", "--allow-empty", "-m", "one"]);
        r.git(&["-c", "advice.addEmbeddedRepo=false", "add", "dir/lib"]);
    };
    let case_only: fn(&TestRepo) = |r| {
        r.git(&["mv", "a.txt", "A.txt"]);
    };
    for (name, theirs, resolving, left) in [
        ("untracked", nothing, untracked_since, "?? dir/\n"),
        ("submodule", submodule, nothing, "?? dir/\n"),
        ("case-only rename", case_only, nothing, ""),
    ] {
        let repo = base();
        clash(&repo);
        on(&repo, "other");
        theirs(&repo);
        repo.git(&["commit", "-q", "--allow-empty", "-m", "theirs too"]);
        on(&repo, "main");
        assert!(!repo.git_ok(&["merge", "-q", "other"]), "{name}");
        resolving(&repo);
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        session
            .merge_abort(id)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(repo.git(&["status", "--porcelain"]), left, "{name}");
    }
}

/// `git switch` answers "Switched" with a file it couldn't replace left behind: committing
/// it would undo the teammate's change.
#[cfg(windows)]
#[test]
fn a_switch_git_calls_done_with_a_stale_file_is_taken_back() {
    for (path, merged) in [("c.txt", false), ("gone.txt", false), ("c.txt", true)] {
        let repo = base();
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        if merged {
            // Aborted in a terminal, a merge leaves gitgud's record of it.
            clash(&repo);
            session.merge(id, "other").unwrap();
            repo.git(&["merge", "--abort"]);
            assert!(repo.path().join(".git/gitgud/merge.json").exists());
        }
        let entries = session.op_log(id).unwrap().len();
        let before = look(&repo, true);
        let paths = [&all()[..], &["gone.txt".into(), "dir/added.txt".into()]].concat();
        let mut held = None;
        // Taken once the check for files in use is over.
        let error = session
            .write_destructive(id, "Check out other", &paths, |r, g| {
                held = Some(hold(&repo, path, FILE_SHARE_READ));
                r.checkout(g, "other")
            })
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("can't check out other") && error.contains(path),
            "{error}"
        );
        assert_eq!(look(&repo, true), before);
        assert_eq!(session.op_log(id).unwrap().len(), entries);
        drop(held);
    }
}

/// One program blocks git, another reads what git wrote before gitgud gets to look at it.
#[cfg(windows)]
#[test]
fn an_action_stopped_halfway_is_taken_back_once_its_files_are_free() {
    use std::time::Duration;

    type Run = fn(&gitgud_core::repo::Repo, &gitgud_core::cli::GitCli) -> Result<(), Error>;
    let switch: Run = |r, g| r.checkout(g, "other");
    let forward: Run = |r, g| {
        g.run(r.root(), &["merge", "-q", "--ff-only", "other"], None)
            .map(drop)
    };

    let stopped = |run: Run, then: &str, share: u32, millis: u64| {
        let repo = base();
        repo.git(&["checkout", "-q", "behind"]);
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let before = look(&repo, true);
        let (free, wait) = std::sync::mpsc::channel::<()>();
        let mut reader = None;
        let paths = [&all()[..], &["gone.txt".into(), "dir/added.txt".into()]].concat();
        let error = session
            .write_destructive(id, "Update", &paths, |r, g| {
                let blocks = hold(&repo, "c.txt", FILE_SHARE_READ);
                let ran = run(r, g);
                drop(blocks);
                let reads = hold(&repo, then, share);
                reader = Some(std::thread::spawn(move || {
                    let _ = wait.recv_timeout(Duration::from_millis(millis));
                    drop(reads);
                }));
                ran
            })
            .unwrap_err()
            .to_string();
        drop(free);
        reader.unwrap().join().unwrap();
        if millis < 1000 {
            assert_eq!(look(&repo, true), before, "{then} {share}: {error}");
        } else {
            // A file older than the index isn't read to be checked, only found in use when put back.
            let refused = ["before committing", "couldn't all be put back"];
            assert!(
                error.contains("a.txt") && refused.iter().any(|r| error.contains(r)),
                "{error}"
            );
        }
    };

    // Each waits for its file, so all at once.
    std::thread::scope(|scope| {
        for (run, then, share, millis) in [
            (switch, "a.txt", 0, 700),
            (switch, "c.txt", 0, 700),
            (switch, "a.txt", FILE_SHARE_READ, 700),
            (forward, "a.txt", 0, 700),
            (forward, "a.txt", FILE_SHARE_READ, 700),
            (switch, "a.txt", 0, 60_000),
            (forward, "a.txt", 0, 60_000),
        ] {
            let stopped = &stopped;
            scope.spawn(move || stopped(run, then, share, millis));
        }
    });
}

/// Its entry still knows the files it changed, so Undo finishes the job later.
#[cfg(windows)]
#[test]
fn an_action_that_couldnt_be_taken_back_is_undone_whole_later() {
    let repo = base();
    repo.git(&["checkout", "-q", "behind"]);
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let before = look(&repo, true);
    let paths = [&all()[..], &["gone.txt".into(), "dir/added.txt".into()]].concat();
    let mut held = None;
    let error = session
        .write_destructive(id, "Update", &paths, |r, g| {
            let blocks = hold(&repo, "c.txt", FILE_SHARE_READ);
            let ran = r.checkout(g, "other");
            drop(blocks);
            held = Some(hold(&repo, "a.txt", FILE_SHARE_READ));
            ran
        })
        .unwrap_err()
        .to_string();
    assert!(error.contains("couldn't all be put back"), "{error}");
    drop(held);

    let entry = &session.op_log(id).unwrap()[0];
    assert_eq!(entry.action, "Update (failed)");
    assert!(entry.paths.contains(&"a.txt".to_owned()), "{entry:?}");
    session.undo(id).unwrap();
    assert_eq!(look(&repo, true), before);
}

/// The refs and the index went back, then git could write no file: Undo starts from there.
#[test]
fn an_action_taken_back_but_for_its_files_is_undone_whole_later() {
    let repo = base();
    repo.git(&["checkout", "-q", "behind"]);
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let before = look(&repo, true);
    let paths = [&all()[..], &["gone.txt".into(), "dir/added.txt".into()]].concat();
    let attributes = repo.path().join(".git/info/attributes");
    let error = session
        .write_destructive(id, "Update", &paths, |r, g| {
            r.checkout(g, "other")?;
            repo.write("c.txt", "old\n");
            // The first file is written, and none after it.
            repo.git(&["config", "filter.once.clean", "cat"]);
            repo.git(&["config", "filter.once.smudge", "mkdir .git/once && cat"]);
            repo.git(&["config", "filter.once.required", "true"]);
            std::fs::create_dir_all(attributes.parent().unwrap()).unwrap();
            std::fs::write(&attributes, "*.txt filter=once\n").unwrap();
            Ok(())
        })
        .unwrap_err()
        .to_string();
    assert!(error.contains("couldn't all be put back"), "{error}");
    assert_eq!(rev(&repo, "HEAD"), rev(&repo, "behind"), "{error}");
    std::fs::remove_file(&attributes).unwrap();

    session.undo(id).unwrap();
    assert_eq!(look(&repo, true), before);
}

/// The op log's own ways back, which git has no word for.
#[cfg(windows)]
#[test]
fn a_file_held_open_stops_undo_redo_and_restores_before_they_start() {
    type Back = fn(&Session, u32, u64) -> Result<(), Error>;
    let undo: Back = |s, id, _| s.undo(id).map(drop);
    let redo: Back = |s, id, _| s.redo(id).map(drop);
    let restore_to: Back = |s, id, entry| s.restore_to(id, entry).map(drop);
    let restore_files: Back = |s, id, entry| s.restore_files(id, entry).map(drop);

    for (name, back, undone) in [
        ("undo", undo, false),
        ("redo", redo, true),
        ("restore the repo", restore_to, false),
        ("restore files", restore_files, false),
    ] {
        let repo = base();
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        session.merge(id, "other").unwrap();
        let entry = session.op_log(id).unwrap()[0].id;
        if undone {
            session.undo(id).unwrap();
        }
        let before = look(&repo, true);
        let held = hold(&repo, "c.txt", FILE_SHARE_READ);
        let error = back(&session, id, entry).unwrap_err().to_string();
        assert!(error.contains("c.txt"), "{name}: {error}");
        assert_eq!(look(&repo, true), before, "{name}");
        drop(held);
        back(&session, id, entry).unwrap();
        assert_ne!(look(&repo, true).files, before.files, "{name}");
    }
}

/// An agent commits in a linked worktree while an action runs here.
#[test]
fn neither_a_failed_action_nor_undo_moves_another_worktrees_branch() {
    for fails in [true, false] {
        let repo = base();
        repo.git(&["branch", "agent"]);
        let folder = tempfile::tempdir().unwrap();
        let there = folder.path().join("agent");
        let there = there.to_str().unwrap();
        repo.git(&["worktree", "add", "-q", there, "agent"]);
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let before = look(&repo, true).files;

        let ran = session.write_destructive(id, "Check out other", &all(), |r, g| {
            repo.git(&[
                "-C",
                there,
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "agent work",
            ]);
            if fails {
                repo.write("a.txt", "new\n");
                return Err(Error::Refused("git gave up".into()));
            }
            r.checkout(g, "other")
        });
        assert_eq!(ran.is_err(), fails);
        if !fails {
            session.undo(id).unwrap();
            assert_eq!(repo.git(&["branch", "--show-current"]), "main\n");
        }
        assert_eq!(look(&repo, true).files, before);
        assert_eq!(
            repo.git(&["log", "-1", "--format=%s", "agent"]),
            "agent work\n"
        );
    }
}

#[test]
fn a_rename_of_a_branch_another_worktree_is_on_is_not_undone_by_half() {
    let repo = base();
    let folder = tempfile::tempdir().unwrap();
    let there = folder.path().join("behind");
    repo.git(&["worktree", "add", "-q", there.to_str().unwrap(), "behind"]);
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session.rename_branch(id, "behind", "later").unwrap();
    let before = look(&repo, true);
    let error = session.undo(id).unwrap_err().to_string();
    assert!(error.contains("later"), "{error}");
    assert_eq!(look(&repo, true), before);
}

/// Unity saves a scene while git is failing: the save is nowhere else.
#[test]
fn a_file_saved_during_a_failing_action_is_never_put_back() {
    let repo = base();
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let error = session
        .write_destructive(id, "Check out other", &all(), |_, _| {
            repo.write("a.txt", "new\n").write("d.txt", "my save\n");
            Err::<(), _>(Error::Refused("git gave up".into()))
        })
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("git gave up") && error.contains("d.txt"),
        "{error}"
    );
    assert_eq!(look(&repo, true).files["d.txt"], "my save\n");
    assert_eq!(
        session.op_log(id).unwrap()[0].action,
        "Check out other (failed)"
    );
    session.undo(id).unwrap();
    assert_eq!(look(&repo, true).files["a.txt"], "old\n");
}

#[cfg(windows)]
#[test]
fn a_file_saved_during_a_switch_that_left_one_behind_is_never_put_back() {
    let repo = base();
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let mut held = None;
    let error = session
        .write_destructive(id, "Check out other", &all(), |r, g| {
            held = Some(hold(&repo, "c.txt", FILE_SHARE_READ));
            r.checkout(g, "other")?;
            repo.write("d.txt", "my save\n");
            Ok(())
        })
        .unwrap_err()
        .to_string();
    drop(held);
    assert!(
        error.contains("c.txt") && error.contains("d.txt"),
        "{error}"
    );
    assert_eq!(look(&repo, true).files["d.txt"], "my save\n");
}

#[test]
fn a_switch_whose_hook_complains_stays_switched_like_gits() {
    let repo = base();
    hook(&repo, "post-checkout", "exit 1");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session.checkout(id, "other").unwrap_err();
    assert_eq!(repo.git(&["branch", "--show-current"]), "other\n");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn what_a_hook_reformats_while_refusing_a_continue_stays_to_be_staged() {
    let repo = base();
    clash(&repo);
    assert!(!repo.git_ok(&["cherry-pick", "other"]));
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session
        .resolve_with(id, "notes.txt", "both\n", "edited")
        .unwrap();
    hook(&repo, "pre-commit", "echo formatted > notes.txt; exit 1");
    session
        .sequencer_step(id, SequencerStep::Continue)
        .unwrap_err();
    let now = look(&repo, true);
    assert_eq!(now.files["notes.txt"], "formatted\n");
    assert_eq!(now.in_progress, ["CHERRY_PICK_HEAD"]);
}

#[test]
fn a_merge_can_be_aborted_after_an_undo_during_it() {
    let repo = base();
    clash(&repo);
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let before = look(&repo, true);
    session.merge(id, "other").unwrap();
    session.discard(id, &["a.txt".into()]).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    session.undo(id).unwrap();
    session.merge_abort(id).unwrap();
    assert_eq!(look(&repo, true), before);
}

#[test]
fn a_submodule_left_where_it_is_stops_nothing() {
    let library = TestRepo::init();
    library.write("lib.txt", "1\n").commit_all("one");
    let repo = base();
    let url = library.path().to_str().unwrap();
    let allow = "protocol.file.allow=always";
    repo.git(&["-c", allow, "submodule", "-q", "add", url, "lib"]);
    repo.commit_all("library");
    repo.git(&["checkout", "-q", "-b", "newer"]);
    let lib = repo.path().join("lib");
    let lib = lib.to_str().unwrap();
    repo.git(&["-C", lib, "config", "user.name", "gitgud tests"]);
    repo.git(&["-C", lib, "config", "user.email", "tests@gitgud.invalid"]);
    repo.git(&["-C", lib, "commit", "-q", "--allow-empty", "-m", "two"]);
    repo.commit_all("newer library");
    repo.git(&["checkout", "-q", "main"]);
    repo.git(&["submodule", "-q", "update"]);
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    session.checkout(id, "newer").unwrap();
    assert_eq!(repo.git(&["branch", "--show-current"]), "newer\n");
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

/// git fails halfway for a reason nobody can see coming, like an LFS file it can't download.
#[test]
fn a_filter_failing_halfway_leaves_everything_as_it_was() {
    each_case(|case, base| {
        let (repo, session, id) = start(case, base);
        std::fs::write(
            repo.path().join(".git/info/attributes"),
            "c.txt filter=broken\n",
        )
        .unwrap();
        std::fs::write(
            repo.path().join(".git/smudge.sh"),
            "all=$(cat; echo .)\nall=${all%.}\n[ \"$all\" = \"$1\n\" ] && exit 1\nprintf %s \"$all\"\n",
        )
        .unwrap();
        repo.git(&["config", "filter.broken.clean", "cat"]);
        let smudge = format!("sh .git/smudge.sh {}", case.writes);
        repo.git(&["config", "filter.broken.smudge", &smudge]);
        repo.git(&["config", "filter.broken.required", "true"]);
        let before = look(&repo, true);
        let Err(error) = (case.gitgud)(&session, id, &repo) else {
            return Err("went through a file it couldn't write".into());
        };
        same(&look(&repo, true), &before, &format!("half done ({error})"))
    });
}
