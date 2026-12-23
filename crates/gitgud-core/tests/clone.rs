use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

use gitgud_core::cli::GitCli;
use gitgud_core::clone::{CloneSpec, clone_repo};
use gitgud_core::git;
use gitgud_core::repo::{self, Error};
use gitgud_core::task::{Cancel, Progress};
use gitgud_core::testing::TestRepo;

fn cli() -> GitCli {
    GitCli::new(&git::locate().unwrap())
}

fn spec<'a>(url: &'a str, dest: &'a Path) -> CloneSpec<'a> {
    CloneSpec {
        url,
        dest,
        long_paths: false,
        skip_lfs: false,
    }
}

#[test]
fn clone_local_repo_reports_progress_and_sets_longpaths() {
    let origin = TestRepo::init();
    for i in 0..5 {
        origin
            .write(&format!("file-{i}.txt"), &format!("data {i}\n"))
            .commit_all(&format!("c{i}"));
    }
    let bare_dir = tempfile::tempdir().unwrap();
    let bare = bare_dir.path().join("origin.git");
    origin.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);

    let dest_root = tempfile::tempdir().unwrap();
    let dest = dest_root.path().join("my-clone");
    let mut progress: Vec<Progress> = Vec::new();

    let cloned = clone_repo(
        &cli(),
        CloneSpec {
            long_paths: true,
            ..spec(bare.to_str().unwrap(), &dest)
        },
        &Cancel::default(),
        &mut |p| progress.push(p),
    )
    .unwrap();

    assert_eq!(cloned, dest);
    let r = repo::open(&dest).unwrap();
    assert_eq!(r.status().unwrap().entries.len(), 0);
    let lp = cli()
        .run(&dest, &["config", "--local", "core.longpaths"], None)
        .unwrap();
    assert_eq!(lp.trim(), "true");

    // Cloning into a non-empty existing directory is refused cleanly.
    let err = clone_repo(
        &cli(),
        spec(bare.to_str().unwrap(), &dest),
        &Cancel::default(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(err, Error::Refused(_)), "{err:?}");
}

#[test]
fn cancel_clone_kills_process_tree_and_cleans_up_partial_dest() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hold = std::thread::spawn(move || {
        let _conn = listener.accept();
        std::thread::sleep(Duration::from_secs(10));
    });

    let dest_root = tempfile::tempdir().unwrap();
    let dest = dest_root.path().join("aborted-clone");
    let url = format!("http://{addr}/slow/repo.git");
    let cancel = Cancel::default();

    let result = std::thread::scope(|s| {
        let handle = s.spawn(|| clone_repo(&cli(), spec(&url, &dest), &cancel, &mut |_| {}));
        // Give git + remote-http time to spawn and connect to the listener.
        let deadline = Instant::now() + Duration::from_millis(400);
        while Instant::now() < deadline && !dest.exists() {
            std::thread::sleep(Duration::from_millis(20));
        }
        cancel.cancel();
        handle.join().unwrap()
    });

    drop(hold);
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    assert!(!dest.exists(), "partial clone directory was not cleaned up");
}

#[test]
fn clone_downloads_lfs_files_with_one_meter_after_the_checkout() {
    let origin = TestRepo::init();
    origin.git(&["lfs", "install", "--local"]);
    origin
        .write(
            ".gitattributes",
            "*.bin filter=lfs diff=lfs merge=lfs -text
",
        )
        .write("one.bin", "first bytes")
        .write("two.bin", "second bytes")
        .commit_all("art");
    let bare_dir = tempfile::tempdir().unwrap();
    let bare = bare_dir.path().join("origin.git");
    std::process::Command::new("git")
        .args(["init", "-q", "--bare", "-b", "main"])
        .arg(&bare)
        .status()
        .unwrap();
    origin.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    origin.git(&["push", "-q", "origin", "main"]);

    let dest_root = tempfile::tempdir().unwrap();
    let dest = dest_root.path().join("lfs-clone");
    let mut seen: Vec<Progress> = Vec::new();
    clone_repo(
        &cli(),
        spec(bare.to_str().unwrap(), &dest),
        &Cancel::default(),
        &mut |p| seen.push(p),
    )
    .unwrap();

    let last = seen
        .iter()
        .rfind(|p| p.phase == "Downloading LFS files")
        .unwrap_or_else(|| panic!("{seen:?}"));
    assert_eq!((last.done, last.total, last.percent), (2, 2, 100));
    let size = ("first bytes".len() + "second bytes".len()) as u64;
    let bytes = last.bytes.as_ref().unwrap();
    assert_eq!((bytes.done, bytes.total), (size, size));
    assert!(seen.iter().any(|p| p.phase == "Updating files"), "{seen:?}");
    assert_eq!(
        std::fs::read_to_string(dest.join("two.bin")).unwrap(),
        "second bytes"
    );
    let r = repo::open(&dest).unwrap();
    assert_eq!(r.status().unwrap().entries.len(), 0);
}

#[test]
fn clone_of_an_empty_repo_succeeds() {
    let bare_dir = tempfile::tempdir().unwrap();
    let bare = bare_dir.path().join("empty.git");
    std::process::Command::new("git")
        .args(["init", "-q", "--bare"])
        .arg(&bare)
        .status()
        .unwrap();
    let dest_root = tempfile::tempdir().unwrap();
    let dest = dest_root.path().join("empty");
    clone_repo(
        &cli(),
        spec(bare.to_str().unwrap(), &dest),
        &Cancel::default(),
        &mut |_| {},
    )
    .unwrap();
    assert!(dest.join(".git").exists());
}

#[test]
fn a_failed_clone_empties_the_folder_you_made_for_it() {
    let origin = TestRepo::init();
    origin.git(&["lfs", "install", "--local"]);
    origin
        .write(".gitattributes", "*.bin filter=lfs -text\n")
        .write("one.bin", "bytes the bare repo below won't have")
        .commit_all("art");
    let bare_dir = tempfile::tempdir().unwrap();
    let bare = bare_dir.path().join("origin.git");
    origin.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    let dest = tempfile::tempdir().unwrap();

    let err = clone_repo(
        &cli(),
        spec(bare.to_str().unwrap(), dest.path()),
        &Cancel::default(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(!matches!(err, Error::Refused(_)), "{err:?}");
    assert_eq!(std::fs::read_dir(dest.path()).unwrap().count(), 0);
}

#[test]
fn clone_rejects_option_like_url() {
    let dest_root = tempfile::tempdir().unwrap();
    let dest = dest_root.path().join("bad");
    let err = clone_repo(
        &cli(),
        spec("--upload-pack=evil", &dest),
        &Cancel::default(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(err, Error::Refused(_)), "{err:?}");
}
