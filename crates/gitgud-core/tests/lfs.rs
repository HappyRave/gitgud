use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use gitgud_core::cli::GitCli;
use gitgud_core::git::locate;
use gitgud_core::lfs::{LfsLock, lfs_info, lfs_lock, lfs_locks_list, lfs_unlock};
use gitgud_core::remote::PushSpec;
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use gitgud_core::testing::TestRepo;
use serde_json::{Value, json};

#[test]
fn lfs_parses_attributes_and_disables_locks_on_bitbucket_cloud() {
    let repo = TestRepo::init();
    repo.write(
        ".gitattributes",
        "*.psd filter=lfs diff=lfs merge=lfs -text\n*.png filter=lfs diff=lfs merge=lfs -text\n",
    )
    .commit_all("attributes");
    repo.git(&[
        "remote",
        "add",
        "origin",
        "https://bitbucket.org/team/game.git",
    ]);

    let git = GitCli::new(&locate().unwrap());
    let opened = gitgud_core::repo::open(repo.path()).unwrap();

    let info = lfs_info(&git, &opened).unwrap();
    assert!(info.tracked);
    assert!(!info.supports_locks);
    assert!(
        info.locks_unsupported_reason
            .as_deref()
            .unwrap()
            .contains("Bitbucket Cloud")
    );

    assert!(lfs_locks_list(&git, &opened).unwrap().is_empty());
    let err = lfs_lock(&git, &opened, "Art/Hero.psd").unwrap_err();
    assert!(matches!(err, Error::Refused(_)));
    let err2 = lfs_unlock(&git, &opened, "Art/Hero.psd", false).unwrap_err();
    assert!(matches!(err2, Error::Refused(_)));
}

/// An LFS server that keeps locks: `(path, owner)`, the ones of "me" being ours. It doesn't
/// say whose they are once the flag is set.
#[derive(Clone, Default)]
struct LockServer(Arc<Mutex<Vec<(String, String)>>>, Arc<AtomicBool>);

impl LockServer {
    /// Serves on a free port; returns the address for `lfs.url`.
    fn start(&self) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = self.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let server = server.clone();
                std::thread::spawn(move || server.answer(stream.unwrap()));
            }
        });
        url
    }

    fn answer(&self, mut stream: TcpStream) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut request = String::new();
        reader.read_line(&mut request).unwrap();
        let mut length = 0;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            if header.trim().is_empty() {
                break;
            }
            if let Some(n) = header.to_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        let mut parts = request.split(' ');
        let (method, path) = (parts.next().unwrap(), parts.next().unwrap());
        let (status, answer) = self.route(method, path, &body);
        let answer = answer.to_string();
        write!(
            stream,
            "HTTP/1.1 {status} X\r\nContent-Type: application/vnd.git-lfs+json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        )
        .unwrap();
    }

    fn route(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let mut locks = self.0.lock().unwrap();
        // The path is the id too, so an unlock names its file.
        let lock = |(path, owner): &(String, String)| json!({ "id": path.replace('/', "_"), "path": path, "locked_at": "2026-12-16T09:00:00Z", "owner": { "name": owner } });
        if method == "GET" {
            // An unlock asks which lock its file has.
            let asked = path.split_once("path=").map(|(_, p)| p.replace("%2F", "/"));
            let asked = asked.as_deref().map(|p| p.split('&').next().unwrap());
            let found = locks
                .iter()
                .filter(|(path, _)| asked.is_none_or(|p| p == path));
            return (200, json!({ "locks": found.map(lock).collect::<Vec<_>>() }));
        }
        if path == "/locks" {
            let new = (body["path"].as_str().unwrap().to_owned(), "me".to_owned());
            locks.push(new.clone());
            return (201, json!({ "lock": lock(&new) }));
        }
        if path == "/locks/verify" {
            if self.1.load(Ordering::Relaxed) {
                return (404, json!({ "message": "no such endpoint" }));
            }
            let side = |ours: bool| -> Vec<Value> {
                let mine = locks.iter().filter(|(_, owner)| (owner == "me") == ours);
                mine.map(lock).collect()
            };
            return (200, json!({ "ours": side(true), "theirs": side(false) }));
        }
        let id = path
            .strip_prefix("/locks/")
            .and_then(|p| p.strip_suffix("/unlock"))
            .unwrap();
        let at = locks
            .iter()
            .position(|(p, _)| p.replace('/', "_") == id)
            .unwrap();
        if locks[at].1 != "me" && body["force"] != true {
            return (403, json!({ "message": "someone else's lock" }));
        }
        (200, json!({ "lock": lock(&locks.remove(at)) }))
    }

    fn hold(&self, path: &str, owner: &str) {
        self.0.lock().unwrap().push((path.into(), owner.into()));
    }

    fn held(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().map(|l| l.0.clone()).collect()
    }
}

/// `main` pushed to an origin, whose LFS locks `LockServer` keeps.
fn with_locks() -> (TestRepo, tempfile::TempDir, LockServer, Session, u32) {
    let repo = TestRepo::init();
    for file in ["Art/Boat.psd", "Art/Crane.psd", "Art/Pier.psd"] {
        repo.write(file, "v1\n");
    }
    repo.commit_all("art");
    let bare = tempfile::tempdir().unwrap();
    let origin = bare.path().to_str().unwrap();
    repo.git(&["init", "-q", "--bare", "-b", "main", origin]);
    repo.git(&["remote", "add", "origin", origin]);
    repo.git(&["push", "-q", "-u", "origin", "main"]);
    let server = LockServer::default();
    repo.git(&["config", "lfs.url", &server.start()]);
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    (repo, bare, server, session, id)
}

fn sides(locks: &[LfsLock]) -> Vec<(&str, bool)> {
    let mut sides: Vec<_> = locks.iter().map(|l| (l.path.as_str(), l.ours)).collect();
    sides.sort_unstable();
    sides
}

#[test]
fn files_lock_and_unlock_and_a_teammates_lock_needs_force() {
    let (_repo, _bare, server, session, id) = with_locks();
    server.hold("Art/Pier.psd", "ana");
    session.lfs_lock(id, "Art/Boat.psd").unwrap();
    assert_eq!(
        sides(&session.lfs_locks(id).unwrap()),
        [("Art/Boat.psd", true), ("Art/Pier.psd", false)]
    );

    session.lfs_unlock(id, "Art/Boat.psd", false).unwrap();
    session.lfs_unlock(id, "Art/Pier.psd", false).unwrap_err();
    assert_eq!(server.held(), ["Art/Pier.psd"]);
    session.lfs_unlock(id, "Art/Pier.psd", true).unwrap();
    assert!(session.lfs_locks(id).unwrap().is_empty());
}

#[test]
fn a_server_that_cant_verify_locks_still_lists_them() {
    let (_repo, _bare, server, session, id) = with_locks();
    server.hold("Art/Boat.psd", "gitgud tests");
    server.hold("Art/Pier.psd", "ana");
    server.1.store(true, Ordering::Relaxed);
    assert_eq!(
        sides(&session.lfs_locks(id).unwrap()),
        [("Art/Boat.psd", true), ("Art/Pier.psd", false)]
    );
}

#[test]
fn a_push_offers_our_locks_on_the_files_it_brings() {
    let (repo, _bare, server, session, id) = with_locks();
    server.hold("Art/Boat.psd", "me");
    server.hold("Art/Crane.psd", "me");
    server.hold("Art/Pier.psd", "ana");
    let offered = |to: &str| {
        let locks = session.lfs_locks_in_push(id, "origin", to, "main").unwrap();
        locks.into_iter().map(|l| l.path).collect::<Vec<_>>()
    };
    assert!(offered("main").is_empty(), "nothing to push yet");

    repo.write("Art/Boat.psd", "v2\n")
        .write("Art/Pier.psd", "v2\n")
        .commit_all("repaint");
    assert_eq!(offered("main"), ["Art/Boat.psd"]);
    assert_eq!(
        offered("new"),
        ["Art/Boat.psd", "Art/Crane.psd"],
        "a branch the remote doesn't have yet"
    );
}

#[test]
fn a_push_unlocks_what_it_was_asked_to_and_names_what_stays_locked() {
    let (repo, _bare, server, session, id) = with_locks();
    server.hold("Art/Boat.psd", "me");
    server.hold("Art/Crane.psd", "me");
    server.hold("Art/Pier.psd", "ana");
    repo.write("Art/Boat.psd", "v2\n").commit_all("repaint");

    let push = PushSpec {
        remote: "origin",
        branch: "main",
        remote_branch: "main",
        ..PushSpec::default()
    };
    let unlock = ["Art/Boat.psd".to_owned(), "Art/Pier.psd".to_owned()];
    let pushed = session.push(id, push, &unlock).unwrap();
    assert_eq!(pushed.still_locked, ["Art/Pier.psd"]);
    assert_eq!(server.held(), ["Art/Crane.psd", "Art/Pier.psd"]);
    assert_eq!(
        repo.git(&["rev-list", "--count", "origin/main..main"])
            .trim(),
        "0"
    );
}
