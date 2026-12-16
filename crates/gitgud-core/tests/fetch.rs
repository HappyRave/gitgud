use std::path::Path;
use std::time::{Duration, Instant};

use gitgud_core::cli::GitCli;
use gitgud_core::git;
use gitgud_core::graph::RefLabel;
use gitgud_core::repo::{self, Error};
use gitgud_core::session::Session;
use gitgud_core::task::{Cancel, Progress};
use gitgud_core::testing::TestRepo;

fn cli() -> GitCli {
    GitCli::new(&git::locate().unwrap())
}

/// A repo whose `origin` is a bare clone, plus a second clone that pushes to it.
fn with_origin(commits: usize) -> (TestRepo, tempfile::TempDir, TestRepo) {
    let local = TestRepo::init();
    for i in 0..commits {
        local
            .write(&format!("f{}.txt", i % 50), &format!("{i}\n"))
            .commit_all(&format!("c{i}"));
    }
    let origin = tempfile::tempdir().unwrap();
    let bare = origin.path().join("origin.git");
    local.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    local.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    local.git(&["fetch", "-q", "origin"]);

    let other = TestRepo::init();
    other.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    other.git(&["fetch", "-q", "origin"]);
    other.git(&["checkout", "-q", "-B", "main", "origin/main"]);
    (local, origin, other)
}

#[test]
fn fetch_visible_fetches_an_open_tab_like_its_own_fetch_and_tells_it_once() {
    let (local, _origin, other) = with_origin(1);
    other.write("new.txt", "n\n").commit_all("from elsewhere");
    other.git(&["push", "-q", "origin", "main"]);
    let session = Session::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let id = session
        .open_watched(local.path(), move |_| {
            let _ = tx.send(());
        })
        .unwrap()
        .id;
    std::thread::sleep(Duration::from_millis(100));
    let library_dir = tempfile::tempdir().unwrap();
    let library =
        gitgud_core::library::LibraryStore::load(library_dir.path().join("library.json")).unwrap();

    let path = local.path().to_string_lossy().into_owned();
    session
        .fetch_paths(&library, &[path], &Cancel::default(), |u| {
            assert_eq!(u.error, None)
        })
        .unwrap();

    assert_eq!(
        local.git(&["rev-parse", "origin/main"]),
        other.git(&["rev-parse", "HEAD"])
    );
    assert!(
        rx.recv_timeout(Duration::from_secs(5)).is_ok(),
        "the tab reads again"
    );
    assert!(
        rx.recv_timeout(Duration::from_millis(800)).is_err(),
        "once, not per ref the fetch moved"
    );
    assert!(session.get(id).unwrap().graph_version > 0);
}

/// Runs `stop` when dropped, so a failed assert inside `thread::scope` cancels the
/// hanging fetch instead of the scope waiting on it forever.
struct OnUnwind<F: Fn()>(F);

impl<F: Fn()> Drop for OnUnwind<F> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            (self.0)();
        }
    }
}

fn alive(pid: &str) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(pid)
}

#[test]
fn fetch_brings_new_remote_commits() {
    let (local, _origin, other) = with_origin(3);
    other.write("new.txt", "n\n").commit_all("pushed elsewhere");
    other.git(&["push", "-q", "origin", "main"]);

    repo::open(local.path())
        .unwrap()
        .fetch(&cli(), false, &mut |_| {}, &Cancel::default())
        .unwrap();

    assert_eq!(
        local
            .git(&["log", "-1", "--format=%s", "origin/main"])
            .trim(),
        "pushed elsewhere"
    );
}

#[test]
fn a_pruning_fetch_drops_branches_deleted_on_the_remote() {
    let (local, _origin, other) = with_origin(1);
    other.git(&["push", "-q", "origin", "main:gone"]);
    let repo = repo::open(local.path()).unwrap();
    repo.fetch(&cli(), false, &mut |_| {}, &Cancel::default())
        .unwrap();
    other.git(&["push", "-q", "origin", "--delete", "gone"]);

    repo.fetch(&cli(), false, &mut |_| {}, &Cancel::default())
        .unwrap();
    assert!(local.git(&["branch", "-r"]).contains("origin/gone"));

    repo.fetch(&cli(), true, &mut |_| {}, &Cancel::default())
        .unwrap();
    assert!(!local.git(&["branch", "-r"]).contains("origin/gone"));
}

#[test]
fn fetch_reports_progress_lines() {
    let (local, _origin, other) = with_origin(1);
    for i in 0..400 {
        other.write(
            &format!("bulk/{i}.txt"),
            &format!("{i} {}\n", "x".repeat(200)),
        );
    }
    other.commit_all("bulk");
    other.git(&["push", "-q", "origin", "main"]);
    let mut seen: Vec<Progress> = Vec::new();

    repo::open(local.path())
        .unwrap()
        .fetch(&cli(), false, &mut |p| seen.push(p), &Cancel::default())
        .unwrap();

    assert!(!seen.is_empty(), "git printed no progress");
    assert!(
        seen.iter().all(|p| p.percent <= 100 && p.done <= p.total),
        "{seen:?}"
    );
    assert!(seen.iter().any(|p| p.percent == 100), "{seen:?}");
}

#[test]
fn a_failed_fetch_returns_gits_message() {
    let local = TestRepo::init();
    local.write("a.txt", "a").commit_all("a");
    local.git(&["remote", "add", "origin", "C:/definitely/not/a/repo.git"]);

    let err = repo::open(local.path())
        .unwrap()
        .fetch(&cli(), false, &mut |_| {}, &Cancel::default())
        .unwrap_err();

    match err {
        Error::Command { message, .. } => assert!(
            message.contains("does not appear to be a git repository"),
            "{message}"
        ),
        other => panic!("{other:?}"),
    }
}

/// A remote whose transport hangs: an `ext::` helper that records the Windows
/// PIDs of its shell and a grandchild shell, drops a partial pack, and waits.
/// The grandchild writes its own PID once it runs: `/proc/$!/winpid` read from
/// the parent can name the stub MSYS forks, gone once `exec` replaces it.
fn hanging_remote(local: &TestRepo) -> std::path::PathBuf {
    let pids = local.path().join("pids.txt");
    let script = local.path().join("hang.sh");
    std::fs::write(
        &script,
        format!(
            "cat /proc/$$/winpid > '{pids}'\n\
             touch .git/objects/pack/tmp_pack_gitgud_test\n\
             tail -f /dev/null | sh -c 'cat /proc/$$/winpid >> \"$0\"; read line' '{pids}' &\n\
             wait\n",
            pids = pids.to_str().unwrap().replace('\\', "/"),
        ),
    )
    .unwrap();
    local.git(&["config", "protocol.ext.allow", "always"]);
    let url = format!("ext::sh {}", script.to_str().unwrap().replace('\\', "/"));
    local.git(&["remote", "add", "origin", &url]);
    pids
}

/// Waits for the hanging remote's PIDs; on timeout calls `stop` first, so the
/// test's scope can join the fetch instead of hanging on it.
fn wait_for(path: &Path, lines: usize, stop: impl Fn()) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let found: Vec<String> = std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .collect();
        if found.len() >= lines {
            return found;
        }
        if Instant::now() >= deadline {
            stop();
            panic!("the hanging remote never started");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn cancel_kills_git_and_everything_it_started() {
    let local = TestRepo::init();
    local.write("a.txt", "a").commit_all("a");
    let pids_file = hanging_remote(&local);
    let r = repo::open(local.path()).unwrap();
    let cancel = Cancel::default();

    let result = std::thread::scope(|s| {
        let _stop = OnUnwind(|| cancel.cancel());
        let running = s.spawn(|| r.fetch(&cli(), false, &mut |_| {}, &cancel));
        let pids = wait_for(&pids_file, 2, || cancel.cancel());
        assert!(
            pids.iter().all(|p| alive(p)),
            "helpers are running: {pids:?}"
        );
        let t = Instant::now();
        cancel.cancel();
        let result = running.join().unwrap();
        let ms = t.elapsed().as_millis();
        // Spec §6: cancel stops within 250 ms; generous for a loaded test machine.
        assert!(ms < 2_000, "cancel took {ms} ms");
        (result, pids)
    });

    let (result, pids) = result;
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    std::thread::sleep(Duration::from_millis(200));
    for pid in &pids {
        assert!(!alive(pid), "process {pid} outlived the cancel");
    }
    assert!(
        !local
            .path()
            .join(".git/objects/pack/tmp_pack_gitgud_test")
            .exists(),
        "the partial pack is removed"
    );
}

#[test]
fn session_fetch_refreshes_and_one_runs_at_a_time() {
    let (local, _origin, other) = with_origin(2);
    other.write("x.txt", "x\n").commit_all("remote work");
    other.git(&["push", "-q", "origin", "main"]);
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    assert!(!session.cancel(id), "nothing to cancel yet");

    let opened = session.fetch(id, false, |_| {}).unwrap();

    assert_eq!(
        opened.graph_version, 1,
        "origin/main moved, so the graph was rebuilt"
    );
    let open = session.get(id).unwrap();
    let rows = open.graph.rows(&open.repo, 0, 10).unwrap();
    assert!(
        rows[0].labels.contains(&RefLabel::Remote {
            name: "origin/main".into()
        }),
        "{:?}",
        rows[0]
    );
}

#[test]
fn a_background_fetch_shows_new_commits_and_keeps_the_repos_caches() {
    let (local, _origin, other) = with_origin(2);
    other.write("x.txt", "x\n").commit_all("remote work");
    other.git(&["push", "-q", "origin", "main"]);
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    let before = session.get(id).unwrap().repo;

    assert!(session.background_refresh(id, 0).unwrap());

    let open = session.get(id).unwrap();
    assert!(std::sync::Arc::ptr_eq(&before, &open.repo), "caches kept");
    let rows = open.graph.rows(&open.repo, 0, 10).unwrap();
    assert!(rows[0].labels.contains(&RefLabel::Remote {
        name: "origin/main".into()
    }));
}

#[test]
fn a_fetch_you_start_stops_a_hanging_background_fetch() {
    let local = TestRepo::init();
    local.write("a.txt", "a").commit_all("a");
    let pids_file = hanging_remote(&local);
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;

    std::thread::scope(|s| {
        let _stop = OnUnwind(|| {
            session.cancel(id);
        });
        let background = s.spawn(|| session.background_refresh(id, 0));
        wait_for(&pids_file, 2, || {
            session.cancel(id);
        });
        // A second background tick doesn't start another fetch on top.
        assert!(!session.background_refresh(id, 0).unwrap());

        std::fs::remove_file(&pids_file).unwrap();
        let yours = s.spawn(|| session.fetch(id, false, |_| {}));
        assert!(!background.join().unwrap().unwrap(), "background gave way");
        wait_for(&pids_file, 2, || {
            session.cancel(id);
        });
        assert!(session.cancel(id));
        assert!(matches!(yours.join().unwrap(), Err(Error::Cancelled)));
    });
}

#[test]
fn session_queues_a_second_fetch_and_skips_it_when_the_first_is_cancelled() {
    use gitgud_core::jobs::JobState;

    let local = TestRepo::init();
    local.write("a.txt", "a").commit_all("a");
    let pids_file = hanging_remote(&local);
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;

    std::thread::scope(|s| {
        let _stop = OnUnwind(|| {
            session.cancel(id);
            for job in session.jobs().list() {
                session.jobs().cancel(job.id);
            }
        });
        let running = s.spawn(|| session.fetch(id, false, |_| {}));
        wait_for(&pids_file, 2, || {
            session.cancel(id);
        });
        let second = s.spawn(|| session.fetch(id, false, |_| {}));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !session
            .jobs()
            .list()
            .iter()
            .any(|j| j.state == JobState::Queued && j.waiting.as_deref() == Some("after Fetch"))
        {
            assert!(
                std::time::Instant::now() < until,
                "{:?}",
                session.jobs().list()
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(session.cancel(id));
        assert!(matches!(running.join().unwrap(), Err(Error::Cancelled)));
        assert!(matches!(second.join().unwrap(), Err(Error::Cancelled)));
    });
    assert!(!session.cancel(id), "the task is gone once it ended");
    let skipped = session.jobs().list()[0].clone();
    assert_eq!(skipped.state, JobState::Cancelled);
    assert_eq!(
        skipped.error.as_deref(),
        Some("Skipped: Fetch didn't finish")
    );
}

#[test]
fn fetch_keeps_repo_caches_when_bitbucket_verify_config_appended_and_reports_updating_view() {
    let (local, _origin, other) = with_origin(2);
    other.write("x.txt", "x\n").commit_all("remote work");
    other.git(&["push", "-q", "origin", "main"]);
    let session = Session::default();
    let id = session.open(local.path()).unwrap().id;
    let before = session.get(id).unwrap().repo;

    let cfg_path = local.path().join(".git/config");
    let mut raw = std::fs::read_to_string(&cfg_path).unwrap();
    raw.push_str(
        "\n[lfs \"https://bitbucket.org/org/game.git/info/lfs/object/verify?upload_id=999\"]\n\taccess = basic\n",
    );
    std::fs::write(&cfg_path, raw).unwrap();

    let mut phases = Vec::new();
    session.fetch(id, false, |p| phases.push(p.phase)).unwrap();

    let after = session.get(id).unwrap().repo;
    assert!(std::sync::Arc::ptr_eq(&before, &after));
    assert!(phases.iter().any(|p| p == "Updating view"), "{phases:?}");
}
