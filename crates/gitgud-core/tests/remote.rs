use gitgud_core::jobs::JobKind;
use gitgud_core::remote::{PullOutcome, PullStrategy, PushSpec};
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use gitgud_core::testing::{TestRepo, rev};
use gitgud_core::traffic::traffic;

fn with_remote() -> (TestRepo, tempfile::TempDir, TestRepo) {
    let local = TestRepo::init();
    local.write("a.txt", "1\n").commit_all("base");
    let origin = tempfile::tempdir().unwrap();
    let bare = origin.path().join("origin.git");
    local.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    local.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    local.git(&["fetch", "-q", "origin"]);
    local.git(&["branch", "-q", "--set-upstream-to=origin/main", "main"]);

    let other = TestRepo::init();
    other.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    other.git(&["fetch", "-q", "origin"]);
    other.git(&["checkout", "-q", "-B", "main", "origin/main"]);
    (local, origin, other)
}

fn to_origin(branch: &str) -> PushSpec<'_> {
    PushSpec {
        remote: "origin",
        branch,
        remote_branch: branch,
        ..PushSpec::default()
    }
}

#[test]
fn pull_fast_forwards_and_reports_up_to_date() {
    let (local, _origin, other) = with_remote();
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;

    let up = session.pull(id, PullStrategy::Auto, false).unwrap();
    assert_eq!(up.outcome, PullOutcome::UpToDate);

    other.write("b.txt", "2\n").commit_all("remote commit");
    other.git(&["push", "-q", "origin", "main"]);

    let ff = session.pull(id, PullStrategy::Auto, false).unwrap();
    assert_eq!(ff.outcome, PullOutcome::FastForwarded);
    assert_eq!(
        std::fs::read_to_string(local.path().join("b.txt")).unwrap(),
        "2\n"
    );

    let undone = session.undo(id).unwrap();
    assert!(undone.action.starts_with("Pull "), "{}", undone.action);
    assert!(!local.path().join("b.txt").exists());
}

#[test]
fn diverged_pull_asks_once_and_remembers_strategy() {
    let (local, _origin, other) = with_remote();
    local.git(&["config", "pull.ff", "only"]);
    local.git(&["config", "pull.rebase", "false"]);
    local.write("local.txt", "l\n").commit_all("local commit");
    other.write("remote.txt", "r\n").commit_all("remote commit");
    other.git(&["push", "-q", "origin", "main"]);

    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;

    let diverged = session.pull(id, PullStrategy::Auto, false).unwrap();
    assert_eq!(
        diverged.outcome,
        PullOutcome::Diverged {
            ahead: 1,
            behind: 1,
            upstream: "origin/main".into(),
        }
    );

    let merged = session.pull(id, PullStrategy::Merge, true).unwrap();
    assert_eq!(merged.outcome, PullOutcome::Merged);
    assert_eq!(
        local.git(&["config", "--get", "pull.rebase"]).trim(),
        "false"
    );

    other.write("remote2.txt", "r2\n").commit_all("remote 2");
    other.git(&["push", "-q", "origin", "main"]);
    let auto_merge = session.pull(id, PullStrategy::Auto, false).unwrap();
    assert_eq!(auto_merge.outcome, PullOutcome::Merged);
}

#[test]
fn pull_rebase_remembers_and_stops_on_conflict() {
    let (local, _origin, other) = with_remote();
    local.write("a.txt", "local\n").commit_all("local edit");
    other.write("a.txt", "remote\n").commit_all("remote edit");
    other.git(&["push", "-q", "origin", "main"]);

    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;

    let res = session.pull(id, PullStrategy::Rebase, true).unwrap();
    assert_eq!(res.outcome, PullOutcome::Conflicts);
    assert_eq!(
        local.git(&["config", "--get", "pull.rebase"]).trim(),
        "true"
    );
    assert!(session.rebase_state(id).unwrap().is_some());

    session.undo(id).unwrap();
    assert!(session.rebase_state(id).unwrap().is_none());
    assert_eq!(
        std::fs::read_to_string(local.path().join("a.txt")).unwrap(),
        "local\n"
    );
}

#[test]
fn a_push_names_the_files_it_could_not_unlock() {
    let (local, _origin, _other) = with_remote();
    local.write("ship.psd", "v1\n").commit_all("paint");
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;

    // A folder remote keeps no locks, so giving one back fails.
    let files = ["ship.psd".to_owned()];
    let pushed = session.push(id, to_origin("main"), &files).unwrap();
    assert_eq!(pushed.still_locked, files);
    assert_eq!(pushed.opened.state, None, "a push only moves refs");
    let info = session.get(id).unwrap().repo.push_info(None).unwrap();
    assert_eq!(info.ahead, 0);
}

#[test]
fn a_push_counts_what_it_sent_for_its_repo() {
    let (local, _origin, _other) = with_remote();
    local.write("b.txt", "2\n").commit_all("two");
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    session.push(id, to_origin("main"), &[]).unwrap();

    let folder = local.path().file_name().unwrap().to_str().unwrap();
    let repos = traffic().repos();
    let mine: Vec<_> = repos
        .iter()
        .filter(|r| r.root.as_ref().is_some_and(|root| root.contains(folder)))
        .collect();
    assert_eq!(mine.len(), 1, "{repos:?}");
    assert!(mine[0].today.up > 0, "{mine:?}");
    assert_eq!(
        mine[0].most.as_ref().map(|m| m.kind),
        Some(JobKind::Push),
        "{mine:?}"
    );
}

#[test]
fn push_publish_force_with_lease_and_delete_remote_branch() {
    let (local, _origin, other) = with_remote();
    local.git(&["checkout", "-q", "-b", "feature/ui"]);
    local.write("ui.txt", "v1\n").commit_all("ui v1");

    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;

    let info = session.get(id).unwrap().repo.push_info(None).unwrap();
    assert_eq!(info.branch, "feature/ui");
    assert_eq!(info.remote.as_deref(), Some("origin"));
    assert_eq!(info.upstream, None);
    assert_eq!(info.ahead, 1);
    assert!(!info.needs_force);

    let publish = PushSpec {
        set_upstream: true,
        ..to_origin("feature/ui")
    };
    session.push(id, publish, &[]).unwrap();
    let after = session.get(id).unwrap().repo.push_info(None).unwrap();
    assert_eq!(after.upstream.as_deref(), Some("origin/feature/ui"));
    assert_eq!(after.ahead, 0);

    // Rewrite locally and verify force-with-lease works when up to date,
    // and safely refuses if remote moved underneath.
    local.write("ui.txt", "v2\n").commit_all("amend target");
    local.git(&["reset", "--soft", "HEAD~1"]);
    local.git(&["commit", "-q", "--amend", "-m", "ui v1 rewritten"]);
    let rewritten = session.get(id).unwrap().repo.push_info(None).unwrap();
    assert!(rewritten.needs_force);
    assert_eq!((rewritten.ahead, rewritten.behind), (1, 1));

    let seen = rewritten.upstream_id.unwrap();
    let forced = PushSpec {
        lease: Some(&seen),
        ..to_origin("feature/ui")
    };
    let unseen = PushSpec {
        lease: Some(""),
        ..to_origin("feature/ui")
    };
    assert!(session.push(id, unseen, &[]).is_err(), "the branch exists");
    session.push(id, forced, &[]).unwrap();

    other.git(&["fetch", "-q", "origin"]);
    assert_eq!(
        other
            .git(&["log", "-1", "--format=%s", "origin/feature/ui"])
            .trim(),
        "ui v1 rewritten"
    );

    session
        .delete_remote_branch(id, "origin", "feature/ui")
        .unwrap();
    assert!(!local.git_ok(&[
        "ls-remote",
        "--exit-code",
        "--heads",
        "origin",
        "feature/ui"
    ]));
}

#[test]
fn a_force_push_refuses_commits_fetched_after_it_was_offered() {
    let (local, _origin, other) = with_remote();
    local.git(&["commit", "-q", "--amend", "-m", "rewritten"]);
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    let offered = session.get(id).unwrap().repo.push_info(None).unwrap();

    other.write("b.txt", "2\n").commit_all("theirs");
    other.git(&["push", "-q", "origin", "main"]);
    session.fetch(id, false).unwrap();
    let forced = PushSpec {
        lease: offered.upstream_id.as_deref(),
        ..to_origin("main")
    };
    assert!(session.push(id, forced, &[]).is_err());
    other.git(&["fetch", "-q", "origin"]);
    assert_eq!(rev(&other, "origin/main"), rev(&other, "main"));
}

#[test]
fn a_pull_refuses_when_the_branch_changed_while_it_fetched() {
    let (local, _origin, other) = with_remote();
    local.git(&["branch", "-q", "mine"]);
    other.write("b.txt", "2\n").commit_all("theirs");
    other.git(&["push", "-q", "origin", "main"]);
    local.write(
        ".git/hooks/reference-transaction",
        "#!/bin/sh\nwhile read old new ref; do\n  if [ \"$1 $ref\" = \"committed refs/remotes/origin/main\" ]; then\n    git symbolic-ref HEAD refs/heads/mine\n  fi\ndone\n",
    );
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    let before = rev(&local, "mine");
    let pulled = session.pull(id, PullStrategy::Merge, false);
    assert_eq!(local.git(&["branch", "--show-current"]).trim(), "mine");
    assert!(matches!(pulled, Err(Error::Refused(_))), "{pulled:?}");
    assert_eq!(rev(&local, "mine"), before);
}

#[test]
fn honors_branch_rebase_pull_ff_true_and_matching_remote_override_push_info() {
    let (local, _origin, other) = with_remote();
    other.write("b.txt", "remote\n").commit_all("remote");
    other.git(&["push", "-q", "origin", "main"]);
    local.write("local.txt", "local\n").commit_all("local");

    local.git(&["config", "--local", "branch.main.rebase", "true"]);
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    let res = session.pull(id, PullStrategy::Auto, false).unwrap();
    assert_eq!(res.outcome, PullOutcome::Rebased);

    // With branch.main.rebase unset and pull.ff=true, diverged branch merges instead of refusing ff-only.
    local.git(&["config", "--local", "--unset-all", "branch.main.rebase"]);
    local.git(&["config", "--local", "pull.ff", "true"]);
    other.write("c.txt", "c\n").commit_all("remote 2");
    other.git(&["push", "-q", "origin", "main"]);
    local.write("l2.txt", "l2\n").commit_all("local 2");
    let res2 = session.pull(id, PullStrategy::Auto, false).unwrap();
    assert_eq!(res2.outcome, PullOutcome::Merged);

    // Matching remote override still honors branch.<name>.merge.
    local.git(&[
        "config",
        "--local",
        "branch.main.merge",
        "refs/heads/custom",
    ]);
    session.refresh(id).unwrap();
    let info = session
        .get(id)
        .unwrap()
        .repo
        .push_info(Some("origin"))
        .unwrap();
    assert_eq!(info.remote_branch, "custom");
}

#[test]
fn a_changed_remote_is_the_one_used_at_once() {
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("init");
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    let remote = || {
        let repo = session.get(id).unwrap().repo;
        (repo.primary_remote(), repo.primary_remote_url())
    };
    let is = |name: &str, url: &str| (Some(name.to_owned()), Some(url.to_owned()));
    let (one, two) = ("https://example.com/one.git", "https://example.com/two.git");

    session.remote_add(id, "origin", one).unwrap();
    assert_eq!(remote(), is("origin", one));
    session.remote_set_url(id, "origin", two, false).unwrap();
    assert_eq!(remote(), is("origin", two));
    session.remote_rename(id, "origin", "upstream").unwrap();
    assert_eq!(remote(), is("upstream", two));
    session.remote_remove(id, "upstream").unwrap();
    assert_eq!(remote(), (None, None));
}

#[test]
fn up_to_date_pull_emits_updating_view_and_keeps_repo_caches() {
    let (local, _origin, _other) = with_remote();
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    let before = session.get(id).unwrap().repo;

    let res = session.pull(id, PullStrategy::Auto, false).unwrap();

    assert_eq!(res.outcome, PullOutcome::UpToDate);
    assert!(std::sync::Arc::ptr_eq(
        &before,
        &session.get(id).unwrap().repo
    ));
    let seen = session.jobs().progress_seen();
    assert!(seen.iter().any(|p| p.phase == "Updating view"), "{seen:?}");
    assert!(
        !seen.iter().any(|p| p.phase == "Saving undo snapshot"),
        "{seen:?}"
    );
}
