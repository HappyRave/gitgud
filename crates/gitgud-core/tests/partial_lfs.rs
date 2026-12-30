use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime};

use gitgud_core::partial_lfs::{Level, LfsPlan, Part, PartialState};
use gitgud_core::remote::{PullOutcome, PullStrategy};
use gitgud_core::repo::Error;
use gitgud_core::session::{News, Session};
use gitgud_core::testing::TestRepo;

const POINTER: &str = "version https://git-lfs.github.com/spec/v1\n";

fn guid(n: u8) -> String {
    format!("{n:032x}")
}

fn meta(repo: &TestRepo, path: &str, n: u8) {
    repo.write(
        &format!("{path}.meta"),
        &format!("fileFormatVersion: 2\nguid: {}\n", guid(n)),
    );
}

fn refs(ids: &[u8]) -> String {
    let mut out = String::from("%YAML 1.1\n--- !u!1 &1\nGameObject:\n");
    for &n in ids {
        out.push_str(&format!(
            "  m_Ref: {{fileID: 2100000, guid: {}, type: 2}}\n",
            guid(n)
        ));
    }
    out
}

/// Gives `repo` the one hook of `git lfs install` that matters here.
fn uploads_lfs_files(repo: &TestRepo) {
    repo.write(
        ".git/hooks/pre-push",
        "#!/bin/sh\ngit lfs pre-push \"$@\"\n",
    );
}

/// Dates the index after the files in it. Files as recent as the index may have changed since,
/// so each status would run all of them through git-lfs again.
fn settle(repo: &TestRepo) {
    let index = std::fs::File::options()
        .write(true)
        .open(repo.path().join(".git/index"))
        .unwrap();
    index
        .set_modified(SystemTime::now() + Duration::from_secs(2))
        .unwrap();
}

/// A Unity project pushed with its LFS files to a bare origin, and a clone of it whose
/// LFS files are all pointers, open in a session.
///
/// Main.unity (LFS) → Ship.prefab (LFS) → Hull.mat (text) → Hull.png, and Ship.prefab →
/// Pack/Used.png. Old.unity is disabled in Build Settings and alone uses Old.png.
/// Pack/Unused.png nothing uses; Pack/Crate.fbx is a model nothing uses (a shape).
/// A DLL and a Resources texture Unity loads anyway.
fn partial_clone() -> (TestRepo, tempfile::TempDir, TestRepo, Session, u32) {
    let origin = TestRepo::init();
    origin
        .write(".gitattributes", "*.png filter=lfs diff=lfs merge=lfs -text\n*.unity filter=lfs diff=lfs merge=lfs -text\n*.prefab filter=lfs diff=lfs merge=lfs -text\n*.dll filter=lfs diff=lfs merge=lfs -text\n*.fbx filter=lfs diff=lfs merge=lfs -text\n")
        .write("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 2022.3.0f1\n")
        .write(
            "ProjectSettings/EditorBuildSettings.asset",
            "EditorBuildSettings:\n  m_Scenes:\n  - enabled: 1\n    path: Assets/Scenes/Main.unity\n    guid: 00000000000000000000000000000001\n  - enabled: 0\n    path: Assets/Scenes/Old.unity\n    guid: 00000000000000000000000000000002\n",
        )
        .write("Assets/Scenes/Main.unity", &refs(&[3]))
        .write("Assets/Scenes/Old.unity", &refs(&[7]))
        .write("Assets/Ship.prefab", &refs(&[4, 6]))
        .write("Assets/Hull.mat", &refs(&[5]))
        .write("Assets/Hull.png", "hull pixels")
        .write("Assets/Pack/Used.png", "used pixels")
        .write("Assets/Pack/Unused.png", "unused pixels")
        .write("Assets/Pack/Crate.fbx", "crate mesh")
        .write("Assets/Old.png", "old pixels")
        .write("Assets/Plugins/native.dll", "native code")
        .write("Assets/UI/Resources/Logo.png", "logo pixels");
    for (path, n) in [
        ("Assets/Scenes/Main.unity", 1),
        ("Assets/Scenes/Old.unity", 2),
        ("Assets/Ship.prefab", 3),
        ("Assets/Hull.mat", 4),
        ("Assets/Hull.png", 5),
        ("Assets/Pack/Used.png", 6),
        ("Assets/Old.png", 7),
        ("Assets/Pack/Unused.png", 8),
        ("Assets/Plugins/native.dll", 9),
        ("Assets/UI/Resources/Logo.png", 10),
        ("Assets/Pack/Crate.fbx", 13),
    ] {
        meta(&origin, path, n);
    }
    origin.git(&["add", "-A"]);
    settle(&origin);
    origin.git(&["commit", "-q", "-m", "project"]);
    uploads_lfs_files(&origin);
    let bare_dir = tempfile::tempdir().unwrap();
    let bare = bare_dir.path().join("origin.git");
    std::process::Command::new("git")
        .args(["init", "-q", "--bare", "-b", "main"])
        .arg(&bare)
        .status()
        .unwrap();
    origin.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    // The LFS files go up by hand: the hook would take half of what all this costs.
    origin.git(&["push", "-q", "--no-verify", "origin", "main"]);
    std::fs::rename(origin.path().join(".git/lfs"), bare.join("lfs")).unwrap();

    let clone = TestRepo::init();
    uploads_lfs_files(&clone);
    clone.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    clone.git(&["fetch", "-q", "origin"]);
    clone.git(&[
        "-c",
        "filter.lfs.process=",
        "-c",
        "filter.lfs.smudge=",
        "-c",
        "filter.lfs.required=false",
        "checkout",
        "-q",
        "-B",
        "main",
        "--track",
        "origin/main",
    ]);
    settle(&clone);
    let session = Session::default();
    let id = session.open(clone.path()).unwrap().id;
    (origin, bare_dir, clone, session, id)
}

fn read(repo: &TestRepo, path: &str) -> String {
    std::fs::read_to_string(repo.path().join(path)).unwrap()
}

fn is_pointer(repo: &TestRepo, path: &str) -> bool {
    read(repo, path).starts_with(POINTER)
}

fn part(plan: &LfsPlan, path: &str) -> Part {
    plan.files.iter().find(|f| f.path == path).unwrap().part
}

fn lfs_objects(repo: &TestRepo) -> usize {
    fn count(dir: &Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |entries| {
            entries
                .flatten()
                .map(|e| {
                    if e.path().is_dir() {
                        count(&e.path())
                    } else {
                        1
                    }
                })
                .sum()
        })
    }
    count(&repo.path().join(".git/lfs/objects"))
}

fn on_disk(plan: &LfsPlan, path: &str) -> Option<bool> {
    plan.files
        .iter()
        .find(|f| f.path == path)
        .map(|f| f.on_disk)
}

#[test]
fn a_replan_sees_downloads_and_newly_staged_lfs_files() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    let first = session.lfs_partial_plan(id, None).unwrap();
    assert_eq!(on_disk(&first, "Assets/Hull.png"), Some(false));

    // Downloaded outside gitgud: same HEAD and staged blobs, so the kept list is used.
    clone.git(&["lfs", "pull", "--include", "Assets/Hull.png"]);
    let second = session.lfs_partial_plan(id, None).unwrap();
    assert_eq!(on_disk(&second, "Assets/Hull.png"), Some(true));
    assert_eq!(on_disk(&second, "Assets/Pack/Used.png"), Some(false));
    assert_eq!(second.total, first.total);

    clone.write("Assets/New.png", "new pixels");
    clone.git(&["add", "Assets/New.png"]);
    let third = session.lfs_partial_plan(id, None).unwrap();
    assert_eq!(on_disk(&third, "Assets/New.png"), Some(true));
    assert_eq!(third.total.files, first.total.files + 1);
}

#[test]
fn model_reads_without_fetch_download_nothing() {
    use gitgud_core::image::Version;
    let (_origin, _bare, clone, session, id) = partial_clone();
    let fbx = "Assets/Pack/Crate.fbx";
    let prefab = "Assets/Ship.prefab";

    let refused = session.model_bytes(id, fbx, &Version::Worktree, false);
    assert!(
        matches!(&refused, Err(Error::NotDownloaded(_))),
        "{refused:?}"
    );
    assert!(
        session
            .model_info(id, prefab, &Version::Worktree, false)
            .is_err()
    );
    assert!(
        session
            .inline_meshes(id, prefab, &Version::Worktree, &["1"], false)
            .is_err()
    );
    assert!(
        session
            .terrain_glb(id, prefab, &Version::Worktree, 64, false)
            .is_err()
    );
    assert_eq!(lfs_objects(&clone), 0, "nothing downloaded");

    session
        .model_bytes(id, fbx, &Version::Worktree, true)
        .unwrap();
    session
        .model_info(id, prefab, &Version::Worktree, true)
        .unwrap();
    assert_eq!(lfs_objects(&clone), 2, "with fetch, both came down");
}

fn made_partial() -> (TestRepo, tempfile::TempDir, TestRepo, Session, u32) {
    let (origin, bare, clone, session, id) = partial_clone();
    session
        .lfs_partial_apply(id, Some(PartialState::build()))
        .unwrap();
    (origin, bare, clone, session, id)
}

#[test]
fn downloads_what_the_build_scenes_use_what_unity_always_loads_and_every_shape() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    assert!(is_pointer(&clone, "Assets/Hull.png"));

    let plan = session.lfs_partial_plan(id, None).unwrap();
    assert!(!plan.partial);
    assert_eq!(plan.build_scenes, ["Assets/Scenes/Main.unity"]);
    assert_eq!(plan.total.files, 10);
    // Main.unity, Ship.prefab, Hull.png, Used.png.
    assert_eq!(plan.parts.scenes.files, 4);
    // native.dll, Logo.png.
    assert_eq!(plan.parts.always.files, 2);
    assert_eq!(part(&plan, "Assets/Pack/Crate.fbx"), Part::Shapes);
    let mut cloud: Vec<&str> = plan
        .files
        .iter()
        .filter(|f| f.part == Part::Cloud)
        .map(|f| f.path.as_str())
        .collect();
    cloud.sort_unstable();
    assert_eq!(
        cloud,
        [
            "Assets/Old.png",
            "Assets/Pack/Unused.png",
            "Assets/Scenes/Old.unity"
        ]
    );
    assert_eq!(plan.on_disk.files, 0);
    assert_eq!(plan.freeable.files, 0);
    assert_eq!(plan.to_download.files, 7);
    assert_eq!(
        plan.fetched_to_read, 2,
        "Main.unity and Ship.prefab are read to follow them"
    );
    let pack = plan.packs.iter().find(|p| p.path == "Assets/Pack").unwrap();
    assert_eq!(pack.level, Level::Auto);
    assert_eq!(pack.used_by, ["Assets/Scenes/Main.unity"]);
    assert_eq!(
        (
            pack.parts.scenes.files,
            pack.parts.shapes.files,
            pack.parts.cloud.files
        ),
        (1, 1, 1)
    );
    assert_eq!(pack.cloud_meshes.files, 0, "Auto keeps every shape");
    assert!(
        is_pointer(&clone, "Assets/Scenes/Main.unity"),
        "planning leaves the work tree alone"
    );

    let applied = session
        .lfs_partial_apply(id, Some(PartialState::build()))
        .unwrap();
    assert!(applied.partial);
    assert_eq!(applied.on_disk.files, 7);
    assert_eq!(read(&clone, "Assets/Hull.png"), "hull pixels");
    assert_eq!(read(&clone, "Assets/Pack/Used.png"), "used pixels");
    assert_eq!(read(&clone, "Assets/Pack/Crate.fbx"), "crate mesh");
    assert_eq!(read(&clone, "Assets/Plugins/native.dll"), "native code");
    assert_eq!(read(&clone, "Assets/UI/Resources/Logo.png"), "logo pixels");
    assert!(is_pointer(&clone, "Assets/Pack/Unused.png"));
    assert!(is_pointer(&clone, "Assets/Old.png"));
    assert_eq!(clone.git(&["status", "--porcelain"]).trim(), "");
}

#[test]
fn a_linked_worktrees_choice_leaves_the_main_one_whole() {
    let (_origin, _bare, clone, session, _id) = partial_clone();
    let dir = tempfile::tempdir().unwrap();
    let linked = dir.path().join("linked");
    clone.git(&[
        "-c",
        "filter.lfs.process=git-lfs filter-process --skip",
        "worktree",
        "add",
        "-q",
        "-b",
        "side",
        linked.to_str().unwrap(),
    ]);
    let id = session.open(&linked).unwrap().id;
    session
        .lfs_partial_apply(id, Some(PartialState::build()))
        .unwrap();

    let hull = std::fs::read_to_string(linked.join("Assets/Hull.png")).unwrap();
    assert_eq!(hull, "hull pixels");
    let unused = std::fs::read_to_string(linked.join("Assets/Pack/Unused.png")).unwrap();
    assert!(unused.starts_with(POINTER));
    let include = |root: &Path| {
        let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
        let args = ["config", "--includes", "--get", "lfs.fetchinclude"];
        git.run_status(root, &args, None).unwrap().1
    };
    assert!(include(&linked).contains("Assets/Hull.png"));
    assert_eq!(include(clone.path()), "");
}

#[test]
fn a_whole_repo_plans_to_free_what_the_scenes_dont_use() {
    let (_origin, _bare, _clone, session, id) = partial_clone();
    session.lfs_partial_apply(id, None).unwrap();

    let plan = session
        .lfs_partial_plan(id, Some(PartialState::build()))
        .unwrap();
    assert_eq!(plan.on_disk.files, 10);
    assert_eq!(plan.freeable, plan.parts.cloud);
    assert_eq!(plan.freeable.files, 3);
}

#[test]
fn a_pack_at_all_is_kept_and_lowering_it_frees_only_through_apply() {
    let (_origin, _bare, clone, session, id) = made_partial();
    let all = PartialState {
        kept: vec!["Assets/Pack".into()],
        ..PartialState::build()
    };
    let followed = session.lfs_partial_update(id, Some(all), None).unwrap();
    assert_eq!(followed.downloaded.files, 1);
    let plan = followed.plan.unwrap();
    assert_eq!(plan.state.kept, ["Assets/Pack"]);
    assert_eq!(read(&clone, "Assets/Pack/Unused.png"), "unused pixels");
    // Unused.png, and Crate.fbx: a kept pack's mesh counts as kept, not as a shape.
    assert_eq!(plan.parts.kept.files, 2);
    assert_eq!(plan.on_disk.files, 8, "counted as downloaded at once");
    let pack = plan.packs.iter().find(|p| p.path == "Assets/Pack").unwrap();
    assert_eq!(pack.level, Level::All);
    let include = clone.git(&["config", "lfs.fetchinclude"]);
    assert!(include.contains("Assets/Pack"), "{include}");

    // Back to Auto: nothing is turned into a pointer yet, it waits for Free.
    let lowered = session
        .lfs_partial_update(id, Some(PartialState::build()), None)
        .unwrap()
        .plan
        .unwrap();
    assert_eq!(
        lowered.freeable.files,
        1,
        "{:?}",
        lowered
            .files
            .iter()
            .filter(|f| f.on_disk && f.part == Part::Cloud)
            .collect::<Vec<_>>()
    );
    assert_eq!(read(&clone, "Assets/Pack/Unused.png"), "unused pixels");

    // A local edit is never turned into a pointer.
    clone.write("Assets/Old.png", "my edit");
    session
        .lfs_partial_apply(id, Some(PartialState::build()))
        .unwrap();
    assert!(is_pointer(&clone, "Assets/Pack/Unused.png"));
    assert_eq!(read(&clone, "Assets/Pack/Used.png"), "used pixels");
    assert_eq!(read(&clone, "Assets/Old.png"), "my edit");
    assert_eq!(
        clone.git(&["status", "--porcelain"]).trim(),
        "M Assets/Old.png"
    );
}

#[test]
fn a_lean_pack_leaves_its_shapes_in_the_cloud() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    let lean = PartialState {
        lean: vec!["Assets/Pack".into()],
        ..PartialState::build()
    };
    let plan = session.lfs_partial_apply(id, Some(lean)).unwrap();
    assert_eq!(part(&plan, "Assets/Pack/Crate.fbx"), Part::Cloud);
    assert!(is_pointer(&clone, "Assets/Pack/Crate.fbx"));
    let pack = plan.packs.iter().find(|p| p.path == "Assets/Pack").unwrap();
    assert_eq!(pack.level, Level::Lean);
    assert_eq!(pack.cloud_meshes.files, 1);
    assert_eq!(read(&clone, "Assets/Pack/Used.png"), "used pixels");
}

#[test]
fn each_scene_says_what_it_alone_brings_and_a_switched_off_one_what_it_would_add() {
    let (_origin, _bare, _clone, session, id) = partial_clone();
    let state = PartialState {
        scenes: vec!["Assets/Scenes/Old.unity".into()],
        off: vec!["Assets/Scenes/Old.unity".into()],
        ..PartialState::build()
    };
    let plan = session.lfs_partial_plan(id, Some(state)).unwrap();
    let main = &plan.scenes[0];
    assert_eq!(main.path, "Assets/Scenes/Main.unity");
    assert!(main.on && main.build);
    // Main.unity, Ship.prefab, Hull.png, Used.png.
    assert_eq!(main.alone.files, 4);
    let old = &plan.scenes[1];
    assert!(!old.on && !old.build);
    // Old.unity and Old.png.
    assert_eq!(old.alone.files, 2);
    assert_eq!(part(&plan, "Assets/Old.png"), Part::Cloud);
}

#[test]
fn a_pull_downloads_what_followed_scenes_now_use() {
    let (origin, _bare, clone, session, id) = made_partial();

    // Someone else uses a new file from the pack, and adds one nothing uses.
    origin
        .write("Assets/Hull.mat", &refs(&[5, 11]))
        .write("Assets/Pack/New.png", "new pixels")
        .write("Assets/Pack/Spare.png", "spare pixels");
    meta(&origin, "Assets/Pack/New.png", 11);
    meta(&origin, "Assets/Pack/Spare.png", 12);
    origin.commit_all("use a new prop");
    origin.git(&["push", "-q", "origin", "main"]);

    let pulled = session.pull(id, PullStrategy::Auto, false).unwrap();
    assert_eq!(pulled.outcome, PullOutcome::FastForwarded);
    let lfs = pulled.lfs.unwrap();
    assert_eq!(lfs.downloaded.files, 1);
    assert!(lfs.plan.is_none(), "the pull result stays small");
    assert_eq!(read(&clone, "Assets/Pack/New.png"), "new pixels");
    assert!(is_pointer(&clone, "Assets/Pack/Spare.png"));
    assert!(is_pointer(&clone, "Assets/Pack/Unused.png"));
    let include = clone.git(&["config", "lfs.fetchinclude"]);
    assert!(include.contains("Assets/Pack/New.png"), "{include}");
    assert_eq!(clone.git(&["status", "--porcelain"]).trim(), "");
}

#[test]
fn a_pull_never_turns_files_into_pointers() {
    let (origin, _bare, clone, session, id) = made_partial();

    // Main no longer uses Pack/Used.png, while Unity has the project open.
    origin.write("Assets/Ship.prefab", &refs(&[4]));
    origin.commit_all("drop a prop");
    origin.git(&["push", "-q", "origin", "main"]);
    clone.write("Temp/UnityLockfile", "");

    session.pull(id, PullStrategy::Auto, false).unwrap();
    assert_eq!(read(&clone, "Assets/Pack/Used.png"), "used pixels");
}

#[test]
fn a_checkout_is_followed_through_the_check_and_big_downloads_wait() {
    let (origin, _bare, clone, session, id) = made_partial();
    assert_eq!(session.lfs_follow_check(id).unwrap().to_download.files, 0);

    origin.write("Assets/Hull.mat", &refs(&[5, 8]));
    origin.commit_all("use Unused.png");
    origin.git(&["push", "-q", "origin", "main"]);
    clone.git(&["fetch", "-q", "origin"]);
    clone.git(&[
        "-c",
        "filter.lfs.process=git-lfs filter-process --skip",
        "-c",
        "filter.lfs.smudge=git-lfs smudge --skip -- %f",
        "merge",
        "-q",
        "--ff-only",
        "origin/main",
    ]);

    let check = session.lfs_follow_check(id).unwrap();
    assert!(check.partial);
    assert_eq!(check.to_download.files, 1);
    assert_eq!(session.lfs_follow_check(id).unwrap(), check, "cached");

    let waited = session.lfs_partial_update(id, None, Some(1)).unwrap();
    assert_eq!(waited.waiting.files, 1);
    assert_eq!(waited.downloaded.files, 0);
    assert!(is_pointer(&clone, "Assets/Pack/Unused.png"));

    let followed = session.lfs_partial_update(id, None, None).unwrap();
    assert_eq!(followed.downloaded.files, 1);
    assert_eq!(read(&clone, "Assets/Pack/Unused.png"), "unused pixels");
    assert_eq!(session.lfs_follow_check(id).unwrap().to_download.files, 0);
}

#[test]
fn the_keeper_downloads_what_an_edited_scene_now_uses() {
    let (_origin, _bare, clone, session, id) = made_partial();
    let session = Arc::new(session);
    let mut keeper = session.keeper(id).unwrap();
    keeper.pace.settle = Duration::from_millis(10);
    let (tx, news) = mpsc::channel();
    let tx = Mutex::new(tx);
    let keeping = session.clone();
    let running = std::thread::spawn(move || {
        keeper.run(&keeping, &|n| {
            let _ = tx.lock().unwrap().send(n);
        });
    });
    clone.write("Assets/Hull.mat", &refs(&[5, 8]));
    session.show(id, false).unwrap();

    let followed = loop {
        match news.recv_timeout(Duration::from_secs(30)).unwrap() {
            News::Followed { followed } => break followed,
            News::FollowFailed { error } => panic!("{error}"),
            _ => {}
        }
    };
    assert_eq!(followed.downloaded.files, 1);
    assert_eq!(read(&clone, "Assets/Pack/Unused.png"), "unused pixels");

    session.close(id).unwrap();
    running.join().unwrap();
}

#[test]
fn an_edited_scene_is_followed_and_kept_on_the_list() {
    let (_origin, _bare, clone, session, id) = made_partial();
    // Old.unity is downloaded to be edited, then saved using Unused.png.
    clone.write("Assets/Scenes/Old.unity", &refs(&[7, 8]));

    let check = session.lfs_follow_check(id).unwrap();
    assert_eq!(check.to_download.files, 2, "Old.png and Unused.png");
    let plan = session.lfs_partial_plan(id, None).unwrap();
    assert_eq!(plan.state.scenes, ["Assets/Scenes/Old.unity"], "adopted");
    let old = plan
        .scenes
        .iter()
        .find(|s| s.path.ends_with("Old.unity"))
        .unwrap();
    assert!(old.on && old.edited);

    session.lfs_partial_update(id, None, None).unwrap();
    assert_eq!(read(&clone, "Assets/Old.png"), "old pixels");
}

#[test]
fn an_lfs_file_you_commit_is_kept_after_you_push_it() {
    let (_origin, _bare, clone, session, id) = made_partial();
    clone.write("Assets/Pack/Unused.png", "my pixels");
    clone.commit_all("paint");
    session.lfs_follow_check(id).unwrap();
    clone.git(&["push", "-q", "origin", "main"]);

    let plan = session.lfs_partial_plan(id, None).unwrap();
    assert_eq!(plan.state.kept, ["Assets/Pack/Unused.png"]);
    assert_eq!(part(&plan, "Assets/Pack/Unused.png"), Part::Kept);
    assert_eq!(plan.freeable.files, 0);
}

#[test]
fn a_scene_open_in_unity_is_offered_with_what_it_brings() {
    let (_origin, _bare, clone, session, id) = made_partial();
    clone.write(
        "Library/LastSceneManagerSetup.txt",
        "sceneSetups:\n- path: Assets/Scenes/Old.unity\n  isLoaded: 1\n  isActive: 1\n",
    );
    let check = session.lfs_follow_check(id).unwrap();
    assert_eq!(check.offers.len(), 1);
    assert_eq!(check.offers[0].path, "Assets/Scenes/Old.unity");
    assert_eq!(check.offers[0].alone.files, 2);
    assert_eq!(check.to_download.files, 0, "an offer downloads nothing");

    let followed = session
        .lfs_follow_scene(id, "Assets/Scenes/Old.unity")
        .unwrap();
    assert_eq!(followed.downloaded.files, 2);
    assert_eq!(read(&clone, "Assets/Old.png"), "old pixels");
    assert_eq!(session.lfs_follow_check(id).unwrap().offers.len(), 0);
}

#[test]
fn a_pack_unseen_in_the_dialog_is_new() {
    let (_origin, _bare, _clone, session, id) = made_partial();
    let state = PartialState {
        seen: vec!["Assets".into()],
        ..PartialState::build()
    };
    let plan = session.lfs_partial_plan(id, Some(state)).unwrap();
    let new: Vec<&str> = plan
        .packs
        .iter()
        .filter(|p| p.new)
        .map(|p| p.path.as_str())
        .collect();
    assert!(
        new.contains(&"Assets/Pack") && !new.contains(&"Assets"),
        "{new:?}"
    );
}

#[test]
fn the_include_list_lives_in_a_file_not_on_a_command_line() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    // What an older gitgud wrote: it would win over the include.
    clone.git(&["config", "--local", "lfs.fetchinclude", "Assets/Old.png"]);
    session
        .lfs_partial_apply(id, Some(PartialState::build()))
        .unwrap();

    let origin = clone.git(&["config", "--show-origin", "--get-all", "lfs.fetchinclude"]);
    assert_eq!(origin.lines().count(), 1, "{origin}");
    assert!(origin.contains("gitgud/lfs-include.config"), "{origin}");
    assert!(!origin.contains("Assets/Old.png"), "{origin}");

    session
        .lfs_partial_apply(id, Some(PartialState::build()))
        .unwrap();
    assert_eq!(
        clone
            .git(&["config", "--get-all", "include.path"])
            .lines()
            .count(),
        1
    );
}

#[test]
fn an_edit_status_doesnt_see_is_never_turned_into_a_pointer() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    session.lfs_partial_apply(id, None).unwrap();
    clone.git(&["update-index", "--assume-unchanged", "Assets/Old.png"]);
    clone.write("Assets/Old.png", "my hidden edit");
    assert_eq!(
        clone.git(&["status", "--porcelain"]),
        "",
        "git can't see it"
    );

    session
        .lfs_partial_apply(id, Some(PartialState::build()))
        .unwrap();

    assert_eq!(read(&clone, "Assets/Old.png"), "my hidden edit");
    assert!(is_pointer(&clone, "Assets/Pack/Unused.png"));
}

#[test]
fn a_read_only_file_is_freed_and_stays_read_only() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    session.lfs_partial_apply(id, None).unwrap();
    let file = clone.path().join("Assets/Old.png");
    let mut perms = std::fs::metadata(&file).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&file, perms.clone()).unwrap();

    session
        .lfs_partial_apply(id, Some(PartialState::build()))
        .unwrap();

    assert!(is_pointer(&clone, "Assets/Old.png"));
    assert!(is_pointer(&clone, "Assets/Pack/Unused.png"));
    assert!(std::fs::metadata(&file).unwrap().permissions().readonly());
    assert_eq!(clone.git(&["status", "--porcelain"]), "");
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    std::fs::set_permissions(&file, perms).unwrap();
}

#[test]
fn freeing_with_unity_open_is_refused() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    session.lfs_partial_apply(id, None).unwrap();
    clone.write("Temp/UnityLockfile", "");
    let lock = std::fs::File::open(clone.path().join("Temp/UnityLockfile")).unwrap();
    assert!(matches!(
        session.lfs_partial_apply(id, Some(PartialState::build())),
        Err(Error::Refused(_))
    ));
    assert_eq!(read(&clone, "Assets/Pack/Unused.png"), "unused pixels");
    // A stale lockfile after a crash (handle closed) no longer blocks freeing.
    drop(lock);
    let freed = session
        .lfs_partial_apply(id, Some(PartialState::build()))
        .unwrap();
    assert!(!freed.unity_open);
    assert!(is_pointer(&clone, "Assets/Pack/Unused.png"));
}

#[test]
fn whole_again_downloads_everything_and_forgets_the_choice() {
    let (_origin, _bare, clone, session, id) = made_partial();
    let plan = session.lfs_partial_apply(id, None).unwrap();
    assert!(!plan.partial);
    assert_eq!(plan.on_disk.files, 10);
    assert_eq!(read(&clone, "Assets/Old.png"), "old pixels");
    assert!(!clone.git_ok(&["config", "lfs.fetchinclude"]));
    assert!(!Path::new(&clone.path().join(".git/gitgud/lfs-partial.json")).exists());
}

/// Plans a real project without changing its work tree:
/// `GITGUD_LFS_CORPUS=<repo> cargo test -p gitgud-core --test partial_lfs -- --ignored --nocapture`.
#[test]
#[ignore = "needs GITGUD_LFS_CORPUS"]
fn plans_a_real_project() {
    let root = std::env::var("GITGUD_LFS_CORPUS").expect("set GITGUD_LFS_CORPUS");
    let session = Session::default();
    let id = session.open(&root).unwrap().id;
    let started = std::time::Instant::now();
    let plan = session.lfs_partial_plan(id, None).unwrap();
    let gib = |b: u64| b as f64 / f64::from(1u32 << 30);
    let p = &plan.parts;
    println!(
        "{root}: {} scenes · total {:.2} GiB / {} · scenes {:.2} · always {:.2} · shapes {:.2} / {} · cloud {:.2} / {} · {} packs · read {} from LFS · {:?}",
        plan.scenes.len(),
        gib(plan.total.bytes),
        plan.total.files,
        gib(p.scenes.bytes),
        gib(p.always.bytes),
        gib(p.shapes.bytes),
        p.shapes.files,
        gib(p.cloud.bytes),
        p.cloud.files,
        plan.packs.len(),
        plan.fetched_to_read,
        started.elapsed()
    );
    for s in &plan.scenes {
        println!("  scene {:.2} alone  {}", gib(s.alone.bytes), s.path);
    }
    for pack in plan.packs.iter().take(10) {
        println!(
            "  {:.2} GiB (shapes {:.2}, cloud {:.2}) {} prefabs  {}",
            gib(pack.total.bytes),
            gib(pack.parts.shapes.bytes),
            gib(pack.parts.cloud.bytes),
            pack.prefabs.len(),
            pack.path
        );
    }
    let again = std::time::Instant::now();
    let second = session.lfs_partial_plan(id, None).unwrap();
    assert_eq!(second.parts, plan.parts);
    println!("  planned again in {:?}", again.elapsed());
    // As after an edit: a refresh marks the GUID index stale.
    session.refresh(id).unwrap();
    let edited = std::time::Instant::now();
    session.lfs_partial_plan(id, None).unwrap();
    println!("  planned after a refresh in {:?}", edited.elapsed());

    // What's downloaded is read from the work tree; git-lfs is the oracle.
    let out = std::process::Command::new("git")
        .args(["lfs", "ls-files", "--json"])
        .current_dir(&root)
        .output()
        .unwrap();
    let listed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    for f in listed["files"].as_array().unwrap() {
        let path = f["name"].as_str().unwrap();
        let planned = second.files.iter().find(|p| p.path == path).unwrap();
        if !planned.edited {
            assert_eq!(planned.on_disk, f["checkout"].as_bool().unwrap(), "{path}");
        }
    }
}

#[test]
fn a_cancelled_plan_stops_and_the_next_one_still_plans() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let repo = gitgud_core::repo::open(clone.path()).unwrap();
    let cancel = gitgud_core::task::Cancel::default();
    cancel.cancel();

    let stopped = gitgud_core::partial_lfs::plan(&git, &repo, &PartialState::build(), &cancel);
    assert!(matches!(stopped, Err(Error::Cancelled)), "{stopped:?}");
    // Main.unity was never fetched to be read.
    assert!(is_pointer(&clone, "Assets/Scenes/Main.unity"));

    let plan = session.lfs_partial_plan(id, None).unwrap();
    assert_eq!(plan.parts.scenes.files, 4);
}

/// Makes `clone`'s LFS transfers wait: each writes `started` in the returned folder, then
/// goes on once `go` is there (or after 30 s, so a failed test leaves no process behind).
fn held_transfers(clone: &TestRepo) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().to_str().unwrap().replace('\\', "/");
    let script = format!(
        "touch '{at}/started'\ni=0\nwhile [ ! -e '{at}/go' ] && [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done\nexec git-lfs standalone-file\n"
    );
    std::fs::write(dir.path().join("held.sh"), script).unwrap();
    clone.git(&["config", "lfs.standalonetransferagent", "held"]);
    clone.git(&["config", "lfs.customtransfer.held.path", "sh"]);
    clone.git(&[
        "config",
        "lfs.customtransfer.held.args",
        &format!("{at}/held.sh"),
    ]);
    dir
}

fn wait_for(path: &Path) {
    let since = std::time::Instant::now();
    while !path.exists() {
        assert!(
            since.elapsed().as_secs() < 20,
            "{} never came",
            path.display()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn files_stage_and_commit_while_lfs_files_download() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    session.lfs_partial_plan(id, None).unwrap();
    let held = held_transfers(&clone);
    clone.write("notes.txt", "written meanwhile");

    std::thread::scope(|s| {
        let download = s.spawn(|| session.lfs_partial_apply(id, Some(PartialState::build())));
        wait_for(&held.path().join("started"));
        session.stage(id, &["notes.txt".into()]).unwrap();
        session
            .commit_with(id, "notes", gitgud_core::ops::CommitOptions::default())
            .unwrap();
        assert!(
            !download.is_finished(),
            "the commit waited for the download"
        );
        std::fs::write(held.path().join("go"), "").unwrap();
        download.join().unwrap().unwrap();
    });

    assert_eq!(read(&clone, "Assets/Pack/Used.png"), "used pixels");
    assert!(is_pointer(&clone, "Assets/Pack/Unused.png"));
    assert_eq!(clone.git(&["status", "--porcelain"]).trim(), "");
}

#[test]
fn a_commit_during_the_download_brings_what_it_uses_too() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    let held = held_transfers(&clone);

    std::thread::scope(|s| {
        let download = s.spawn(|| session.lfs_partial_apply(id, Some(PartialState::build())));
        wait_for(&held.path().join("started"));
        let settings = "ProjectSettings/EditorBuildSettings.asset";
        let both = read(&clone, settings).replace("enabled: 0", "enabled: 1");
        clone.write(settings, &both);
        session.stage(id, &[settings.into()]).unwrap();
        session
            .commit_with(
                id,
                "both scenes",
                gitgud_core::ops::CommitOptions::default(),
            )
            .unwrap();
        std::fs::write(held.path().join("go"), "").unwrap();
        let plan = download.join().unwrap().unwrap();
        assert_eq!(plan.to_download.files, 0);
    });

    assert_eq!(read(&clone, "Assets/Old.png"), "old pixels");
    assert!(is_pointer(&clone, "Assets/Pack/Unused.png"));
}

#[test]
fn an_object_the_server_lost_doesnt_keep_the_others_away() {
    let (_origin, bare, clone, session, id) = partial_clone();
    let hull = clone.git(&["show", "HEAD:Assets/Hull.png"]);
    let oid = hull.split("sha256:").nth(1).unwrap()[..64].to_owned();
    let stored = bare
        .path()
        .join("origin.git/lfs/objects")
        .join(&oid[..2])
        .join(&oid[2..4])
        .join(&oid);
    std::fs::remove_file(stored).unwrap();

    let failed = session.lfs_partial_update(id, Some(PartialState::build()), None);

    assert!(failed.is_err());
    assert_eq!(read(&clone, "Assets/Pack/Used.png"), "used pixels");
    assert!(is_pointer(&clone, "Assets/Hull.png"));
}

/// Writing it again would wake the watcher, and a download that fails offline is
/// retried at each status read.
#[test]
fn a_retried_download_leaves_the_config_alone() {
    let (_origin, _bare, clone, session, id) = made_partial();
    let config = clone.path().join(".git/config");
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    std::fs::File::options()
        .write(true)
        .open(&config)
        .unwrap()
        .set_modified(old)
        .unwrap();

    session.lfs_partial_update(id, None, None).unwrap();

    let now = std::fs::metadata(&config).unwrap();
    assert_eq!(now.modified().unwrap(), old);
}

#[test]
fn an_extra_scene_brings_its_files_and_a_missing_one_is_named() {
    let (_origin, _bare, clone, session, id) = partial_clone();
    let state = PartialState {
        scenes: vec!["Assets/Scenes/Old.unity".into(), "Assets/Gone.unity".into()],
        ..PartialState::build()
    };
    let plan = session.lfs_partial_apply(id, Some(state)).unwrap();
    assert_eq!(read(&clone, "Assets/Old.png"), "old pixels");
    assert_eq!(plan.missing, ["Assets/Gone.unity"]);
    assert_eq!(plan.parts.cloud.files, 1);
}

#[test]
fn a_scene_list_in_conflict_stops_the_plan_instead_of_freeing_what_the_scenes_use() {
    for path in [
        "ProjectSettings/EditorBuildSettings.asset",
        "Library/LastSceneManagerSetup.txt",
    ] {
        let (_origin, _bare, clone, session, id) = made_partial();
        assert_eq!(read(&clone, "Assets/Hull.png"), "hull pixels");
        clone.write(
            path,
            "<<<<<<< HEAD\nsceneSetups:\n=======\nEditorBuildSettings: 1\n>>>>>>> other\n",
        );
        let err = session
            .lfs_partial_apply(id, Some(PartialState::build()))
            .unwrap_err();
        assert!(
            matches!(&err, Error::Read(m) if m.contains(path)),
            "{err:?}"
        );
        assert_eq!(read(&clone, "Assets/Hull.png"), "hull pixels");
    }
}

#[cfg(windows)]
#[test]
fn a_file_it_cant_read_stops_the_plan_by_name_instead_of_freeing_what_it_uses() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_origin, _bare, clone, session, id) = partial_clone();
    // Newer than every file, so git's status doesn't read the held one itself.
    std::thread::sleep(Duration::from_millis(50));
    clone.git(&["update-index", "--force-write-index"]);
    for path in [
        "Assets/Hull.mat",
        "ProjectSettings/EditorBuildSettings.asset",
    ] {
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(clone.path().join(path))
            .unwrap();
        let err = session
            .lfs_partial_apply(id, Some(PartialState::build()))
            .unwrap_err();
        assert!(
            matches!(&err, Error::Read(m) if m.contains(path)),
            "{err:?}"
        );
        drop(held);
    }
    session
        .lfs_partial_apply(id, Some(PartialState::build()))
        .unwrap();
    assert_eq!(read(&clone, "Assets/Hull.png"), "hull pixels");
}

#[test]
fn non_lfs_resources_prefab_pulls_referenced_lfs_asset_as_always() {
    let origin = TestRepo::init();
    origin.git(&["lfs", "install", "--local"]);
    origin
        .write(".gitattributes", "*.png filter=lfs diff=lfs merge=lfs -text\n")
        .write("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 2022.3.0f1\n")
        .write(
            "ProjectSettings/EditorBuildSettings.asset",
            "EditorBuildSettings:\n  m_Scenes:\n  - enabled: 1\n    path: \"Assets/Scenes/Main.unity\"\n",
        )
        .write("Assets/Scenes/Main.unity", &refs(&[]))
        .write("Assets/Resources/Hud.prefab", &refs(&[2]))
        .write("Assets/Pack/Icon.png", "icon pixels");
    meta(&origin, "Assets/Scenes/Main.unity", 1);
    meta(&origin, "Assets/Pack/Icon.png", 2);
    meta(&origin, "Assets/Resources/Hud.prefab", 3);
    origin.commit_all("proj");

    let bare_dir = tempfile::tempdir().unwrap();
    let bare = bare_dir.path().join("origin.git");
    std::process::Command::new("git")
        .args(["init", "-q", "--bare", "-b", "main"])
        .arg(&bare)
        .status()
        .unwrap();
    origin.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    origin.git(&["push", "-q", "origin", "main"]);

    let clone = TestRepo::init();
    clone.git(&["lfs", "install", "--local"]);
    clone.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    clone.git(&["fetch", "-q", "origin"]);
    clone.git(&[
        "-c",
        "filter.lfs.process=git-lfs filter-process --skip",
        "-c",
        "filter.lfs.smudge=git-lfs smudge --skip -- %f",
        "checkout",
        "-q",
        "-B",
        "main",
        "origin/main",
    ]);
    let session = Session::default();
    let id = session.open(clone.path()).unwrap().id;
    let plan = session.lfs_partial_plan(id, None).unwrap();
    assert_eq!(plan.build_scenes, ["Assets/Scenes/Main.unity"]);
    assert_eq!(part(&plan, "Assets/Pack/Icon.png"), Part::Always);
}
