use gitgud_core::diff::LineKind;
use gitgud_core::graph::{Graph, GraphOrder, Topology};
use gitgud_core::image::Version;
use gitgud_core::repo;
use gitgud_core::session::Session;
use gitgud_core::testing::TestRepo;

/// base - m1 - merge - top  (main)
///     \ s1 - s2 /          (side)
fn origin() -> TestRepo {
    let origin = TestRepo::init();
    origin
        .write("a.txt", "1\n")
        .write("base.txt", "base\n")
        .commit_all("base");
    origin.git(&["checkout", "-q", "-b", "side"]);
    origin.write("side.txt", "1\n").commit_all("s1");
    origin.write("side.txt", "2\n").commit_all("s2");
    origin.git(&["checkout", "-q", "main"]);
    origin.write("a.txt", "2\n").commit_all("m1");
    origin.git(&["merge", "-q", "--no-ff", "-m", "merge", "side"]);
    origin.write("a.txt", "3\n").commit_all("top");
    origin
}

fn rev(repo: &TestRepo, rev: &str) -> String {
    repo.git(&["rev-parse", rev]).trim().to_owned()
}

/// Checks a fresh walk of `test` against `git log`, in both orders.
fn assert_walks_like_git(test: &TestRepo) {
    let repo = repo::open(test.path()).unwrap();
    for (order, expected) in [
        (GraphOrder::Ancestor, test.cli_topo()),
        (GraphOrder::Date, test.cli_date()),
    ] {
        let t = Topology::walk(&repo, false, order).unwrap();
        let ours: Vec<(String, Vec<String>)> = (0..t.len())
            .map(|row| {
                let parents = t.parents(row).iter().map(|&p| t.id(p as usize).to_string());
                (t.id(row).to_string(), parents.collect())
            })
            .collect();
        assert_eq!(ours, expected, "{order:?}");
    }
}

/// Refreshes the open repo `id` and checks its rows are `git log --date-order`'s.
fn assert_refreshes_like_git(session: &Session, id: u32, test: &TestRepo) {
    session.refresh(id).unwrap();
    let open = session.get(id).unwrap();
    let rows = open.graph.rows(&open.repo, 0, open.graph.len()).unwrap();
    let ours: Vec<String> = rows.into_iter().map(|r| r.id).collect();
    let expected: Vec<String> = test.cli_date().into_iter().map(|(id, _)| id).collect();
    assert_eq!(ours, expected);
    let fresh = Graph::build(&open.repo, false, GraphOrder::Date).unwrap();
    assert_eq!(
        open.graph.rows(&open.repo, 0, 100).unwrap(),
        fresh.rows(&open.repo, 0, 100).unwrap(),
        "lanes too"
    );
}

#[test]
fn a_shallow_clone_opens_and_walks_like_git_log() {
    let clone = origin().shallow_clone(2);
    let opened = Session::default().open(clone.path()).unwrap();
    assert_eq!(opened.rows, 4, "top, merge, s2 and s1");
    assert_walks_like_git(&clone);
}

#[test]
fn the_cut_holds_when_the_older_commits_are_still_here() {
    let origin = origin();
    origin.git(&["commit-graph", "write", "--reachable"]);
    let top = rev(&origin, "main");
    std::fs::write(origin.path().join(".git/shallow"), format!("{top}\n")).unwrap();
    assert_walks_like_git(&origin);
}

#[test]
fn refresh_follows_new_commits_and_a_deeper_history() {
    let origin = origin();
    let clone = origin.shallow_clone(1);
    let session = Session::default();
    let id = session.open(clone.path()).unwrap().id;

    clone.write("mine.txt", "x\n").commit_all("mine");
    assert_refreshes_like_git(&session, id, &clone);

    clone.git(&["fetch", "-q", "--deepen", "1"]);
    assert_refreshes_like_git(&session, id, &clone);
    assert_eq!(session.get(id).unwrap().graph.len(), 5);

    clone.git(&["fetch", "-q", "--unshallow"]);
    assert!(!clone.path().join(".git/shallow").exists());
    assert_refreshes_like_git(&session, id, &clone);
    assert_eq!(session.get(id).unwrap().graph.len(), 7);
}

#[test]
fn an_unshallow_that_also_brings_new_commits_shows_both() {
    let origin = origin();
    let clone = origin.shallow_clone(1);
    let session = Session::default();
    let id = session.open(clone.path()).unwrap().id;

    origin.write("a.txt", "4\n").commit_all("newer");
    clone.git(&["fetch", "-q", "--unshallow"]);
    assert_refreshes_like_git(&session, id, &clone);
    assert_eq!(session.get(id).unwrap().graph.len(), 7);
}

#[test]
fn the_oldest_commit_shows_like_a_root_commit() {
    let clone = origin().shallow_clone(2);
    let session = Session::default();
    let id = session.open(clone.path()).unwrap().id;
    let open = session.get(id).unwrap();
    let merge = rev(&clone, "HEAD~1");

    let detail = open.repo.commit_detail(&merge).unwrap();
    assert!(detail.parents.is_empty());
    let files: Vec<&str> = detail.files.iter().map(|f| f.path.as_str()).collect();
    let git_files = clone.git(&[
        "diff-tree",
        "--root",
        "-r",
        "--no-commit-id",
        "--name-only",
        &merge,
    ]);
    assert_eq!(files, git_files.lines().collect::<Vec<_>>());

    let diff = open.repo.commit_file_diff(&merge, "a.txt").unwrap();
    let lines: Vec<_> = diff.hunks.iter().flat_map(|h| &h.lines).collect();
    assert_eq!(lines.len(), 1);
    assert_eq!((lines[0].kind, &*lines[0].text), (LineKind::Added, "2"));
    assert_eq!(session.commit_stats(id, &merge).unwrap().len(), 3);

    let before = open
        .repo
        .file_at("a.txt", &Version::Parent(merge))
        .unwrap_err();
    assert_eq!(before.to_string(), "a.txt is not in that version");
}

#[test]
fn find_by_changed_file_follows_the_cut() {
    let origin = origin();
    let clone = origin.shallow_clone(2);
    let session = Session::default();
    let id = session.open(clone.path()).unwrap().id;
    let found = |query: &str| -> Vec<String> {
        let open = session.get(id).unwrap();
        let rows = open.graph.rows(&open.repo, 0, open.graph.len()).unwrap();
        let hits = open.graph.find_in_files(&open.repo, query).unwrap();
        hits.into_iter().map(|r| rows[r].subject.clone()).collect()
    };
    assert_eq!(
        found("base.txt"),
        ["merge", "s1"],
        "all the files at the cut"
    );

    clone.git(&["fetch", "-q", "--unshallow"]);
    session.refresh(id).unwrap();
    assert_eq!(found("base.txt"), ["base"]);
}

#[test]
fn file_history_ends_at_the_cut() {
    let clone = origin().shallow_clone(2);
    let session = Session::default();
    let id = session.open(clone.path()).unwrap().id;
    let history = session.file_history(id, "a.txt", None).unwrap();
    let seen: Vec<_> = history.iter().map(|c| (&*c.subject, &*c.change)).collect();
    assert_eq!(seen, [("top", "modified"), ("merge", "added")]);
    let repo = &session.get(id).unwrap().repo;
    for commit in &history {
        repo.commit_file_diff(&commit.id, &commit.path).unwrap();
    }
}

#[test]
fn predictions_take_the_oldest_commit_whole() {
    let clone = origin().shallow_clone(2);
    let session = Session::default();
    let id = session.open(clone.path()).unwrap().id;
    let git = &*session.git().unwrap();
    let repo = &session.get(id).unwrap().repo;

    let conflicted = || -> Vec<String> {
        let out = clone.git(&["diff", "--name-only", "--diff-filter=U"]);
        out.lines().map(str::to_owned).collect()
    };

    let s1 = rev(&clone, "origin/side~1");
    let predicted = repo.predict_cherry_pick(git, &s1).unwrap();
    assert!(!clone.git_ok(&["cherry-pick", &s1]));
    assert_eq!(predicted, conflicted());
    clone.git(&["cherry-pick", "--abort"]);

    clone.git(&["checkout", "-q", "side"]);
    let plan = repo.predict_rebase(git, "main").unwrap();
    assert!(!clone.git_ok(&["rebase", "main"]));
    assert_eq!(plan.commits, 2);
    assert_eq!(plan.conflict.unwrap().paths, conflicted());
}
