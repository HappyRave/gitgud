use std::path::Path;
use std::time::Instant;

use gitgud_core::library::{
    AddRepoEntry, DEFAULT_SCAN_DEPTH, LibraryStore, OpenTabState, display_path, scan_folder,
};
use gitgud_core::remote_url::HostKind;
use gitgud_core::testing::{TestRepo, copy_dir};

fn add(store: &LibraryStore, path: &Path, folder: &str) {
    store
        .add_repos(&[AddRepoEntry {
            path: path.to_string_lossy().into_owned(),
            folder_path: Some(folder.into()),
            name: None,
        }])
        .unwrap();
}

fn folder_id(store: &LibraryStore, name: &str) -> String {
    let snap = store.snapshot().unwrap();
    snap.state
        .folders
        .iter()
        .find(|f| f.name == name)
        .unwrap()
        .id
        .clone()
}

#[test]
fn a_change_that_cant_be_saved_is_not_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("library.json");
    let store = LibraryStore::load(file.clone()).unwrap();
    let repos = [TestRepo::init(), TestRepo::init()];
    // A folder where the file goes: every save fails.
    std::fs::create_dir(&file).unwrap();
    let entry = |r: &TestRepo| AddRepoEntry {
        path: r.path().to_string_lossy().into_owned(),
        folder_path: None,
        name: None,
    };
    assert!(store.add_repos(&[entry(&repos[0])]).is_err());
    assert!(
        store.existing_paths().unwrap().is_empty(),
        "not in memory either"
    );
    assert!(store.snapshot().unwrap().undo_action.is_none());

    std::fs::remove_dir(&file).unwrap();
    store.add_repos(&[entry(&repos[1])]).unwrap();
    let reloaded = LibraryStore::load(file).unwrap();
    assert_eq!(
        reloaded.existing_paths().unwrap().len(),
        1,
        "only the saved one"
    );
}

#[test]
fn the_backup_is_the_library_as_the_run_found_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("library.json");
    let repos = [TestRepo::init(), TestRepo::init(), TestRepo::init()];
    add(
        &LibraryStore::load(file.clone()).unwrap(),
        repos[0].path(),
        "Work",
    );
    let found = std::fs::read_to_string(&file).unwrap();

    let store = LibraryStore::load(file.clone()).unwrap();
    add(&store, repos[1].path(), "Work");
    add(&store, repos[2].path(), "Work");

    assert_eq!(
        std::fs::read_to_string(dir.path().join("library.json.bak")).unwrap(),
        found
    );
}

#[test]
fn tabs_wait_for_a_flush_or_the_next_save() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("library.json");
    let repo = TestRepo::init();
    let tabs = |n: usize| OpenTabState {
        open_paths: (0..n).map(|i| format!("C:/r{i}")).collect(),
        active_path: None,
    };
    let saved = || {
        let store = LibraryStore::load(file.clone()).unwrap();
        store.snapshot().unwrap().state.tabs
    };
    let store = LibraryStore::load(file.clone()).unwrap();

    store.save_tabs(tabs(1)).unwrap();
    assert_eq!(store.snapshot().unwrap().state.tabs, tabs(1));
    assert!(!file.exists(), "not yet on disk");
    store.flush().unwrap();
    assert_eq!(saved(), tabs(1));

    store.save_tabs(tabs(2)).unwrap();
    add(&store, repo.path(), "Work");
    assert_eq!(saved(), tabs(2), "saved along with the repo");

    std::fs::remove_file(&file).unwrap();
    store.flush().unwrap();
    assert!(!file.exists(), "nothing left to write");
    store.save_tabs(tabs(2)).unwrap();
    store.flush().unwrap();
    assert!(!file.exists(), "the same tabs");
}

#[test]
fn a_library_file_that_is_gone_loads_its_backup() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("library.json");
    let repos = [TestRepo::init(), TestRepo::init()];
    let store = LibraryStore::load(file.clone()).unwrap();
    add(&store, repos[0].path(), "Work");
    add(&store, repos[1].path(), "Work");
    drop(store);
    std::fs::remove_file(&file).unwrap();

    let store = LibraryStore::load(file.clone()).unwrap();
    assert_eq!(store.existing_paths().unwrap().len(), 1);
    assert!(!file.exists(), "written by the next save");
    add(&store, repos[1].path(), "Work");
    let reread = LibraryStore::load(file).unwrap();
    assert_eq!(reread.existing_paths().unwrap().len(), 2);
}

#[test]
fn a_library_file_left_broken_by_a_crash_loads_its_backup() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("library.json");
    let repos = [TestRepo::init(), TestRepo::init()];
    let store = LibraryStore::load(file.clone()).unwrap();
    add(&store, repos[0].path(), "Work");
    add(&store, repos[1].path(), "Work");
    drop(store);
    // A crash mid-save: the new file is cut short, the previous one is the backup.
    std::fs::write(&file, "{\"folders\": [").unwrap();

    let store = LibraryStore::load(file.clone()).unwrap();

    assert_eq!(
        store.existing_paths().unwrap().len(),
        1,
        "the save before the last"
    );
    assert!(dir.path().join("library.json.corrupt").exists());
    let leftovers = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .count();
    assert_eq!(leftovers, 0);

    std::fs::write(&file, "garbage").unwrap();
    std::fs::write(dir.path().join("library.json.bak"), "garbage").unwrap();
    assert!(
        LibraryStore::load(file.clone()).is_err(),
        "no good copy: say so"
    );

    let store = LibraryStore::open(file.clone());
    let save = store.save_tabs(OpenTabState::default());
    for why in [
        store.snapshot().unwrap_err().to_string(),
        save.unwrap_err().to_string(),
    ] {
        assert!(why.contains("corrupt library file"), "{why}");
    }
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "garbage",
        "nothing is written over it"
    );
}

#[test]
fn a_library_from_a_newer_gitgud_is_read_when_it_only_adds_fields_and_refused_when_its_format_is_newer()
 {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("library.json");
    let repo = TestRepo::init();
    let path = serde_json::to_string(&repo.path().to_string_lossy()).unwrap();
    let saved = |version: u32| {
        format!(
            r#"{{"version":{version},"folders":[{{"id":"f-1","name":"Work","parentId":null,"order":0,"futureField":1}}],
            "repos":[{{"id":"r-2","name":"repo","path":{path},"folderId":"f-1","pinned":false,"order":0,"lastOpened":null,"cached":null,"later":[1,2]}}],
            "tabs":{{"openPaths":[],"activePath":null,"layout":"new"}},"themes":{{}}}}"#
        )
    };

    std::fs::write(&file, saved(1)).unwrap();
    let store = LibraryStore::load(file.clone()).unwrap();
    assert_eq!(store.existing_paths().unwrap().len(), 1);

    std::fs::write(&file, saved(2)).unwrap();
    let store = LibraryStore::open(file.clone());
    let why = store.snapshot().unwrap_err().to_string();
    assert!(why.contains("newer gitgud"), "{why}");
    assert!(store.save_tabs(OpenTabState::default()).is_err());
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        saved(2),
        "nothing is written over it"
    );
}

#[test]
fn rescan_finds_new_repos_and_gone_ones_and_applies_in_one_undo() {
    let dir = tempfile::tempdir().unwrap();
    let projects = dir.path().join("Projects");
    let seed = TestRepo::init();
    let init = |p: &Path| {
        seed.git(&["init", "-q", &p.to_string_lossy()]);
    };
    for name in ["keep", "doomed", "old/legacy"] {
        init(&projects.join(name));
    }
    let elsewhere = dir.path().join("Elsewhere/other");
    init(&elsewhere);

    let store = LibraryStore::load(dir.path().join("lib.json")).unwrap();
    add(&store, &projects.join("keep"), "Projects");
    add(&store, &projects.join("doomed"), "Projects");
    add(&store, &projects.join("old/legacy"), "Projects / Old");
    add(&store, &elsewhere, "Elsewhere");

    std::fs::remove_dir_all(projects.join("doomed")).unwrap();
    init(&projects.join("fresh"));
    init(&projects.join("old/newer"));

    let scan = store
        .rescan_folder(&folder_id(&store, "Projects"), DEFAULT_SCAN_DEPTH)
        .unwrap();
    assert_eq!(scan.root, display_path(&projects));
    assert_eq!(
        scan.gone
            .iter()
            .map(|g| g.name.as_str())
            .collect::<Vec<_>>(),
        ["doomed"]
    );
    let fresh: Vec<(&str, &str)> = scan
        .groups
        .iter()
        .flat_map(|g| {
            g.repos
                .iter()
                .filter(|r| !r.already_in_library)
                .map(move |r| (r.name.as_str(), g.suggested_folder.as_str()))
        })
        .collect();
    assert_eq!(fresh, [("fresh", "Projects"), ("newer", "Projects / old")]);
    assert!(
        scan.groups
            .iter()
            .flat_map(|g| &g.repos)
            .all(|r| r.name != "other"),
        "a rescan stays inside the folder's own disk folder"
    );

    let entries: Vec<AddRepoEntry> = scan
        .groups
        .iter()
        .flat_map(|g| {
            g.repos
                .iter()
                .filter(|r| !r.already_in_library)
                .map(|r| AddRepoEntry {
                    path: r.path.clone(),
                    folder_path: Some(g.suggested_folder.clone()),
                    name: None,
                })
        })
        .collect();
    let gone: Vec<String> = scan.gone.iter().map(|g| g.id.clone()).collect();
    let snap = store.apply_scan(&entries, &gone).unwrap();
    let names: Vec<&str> = snap.state.repos.iter().map(|r| r.name.as_str()).collect();
    assert!(names.contains(&"fresh") && names.contains(&"newer") && !names.contains(&"doomed"));
    assert_eq!(snap.undo_action.as_deref(), Some("Rescan: add 2, remove 1"));

    let undone = store.undo().unwrap();
    let names: Vec<&str> = undone.state.repos.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["keep", "doomed", "legacy", "other"]);
}

#[test]
fn rescan_of_a_deleted_folder_lists_everything_gone() {
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("Games");
    let seed = TestRepo::init();
    for name in ["a", "b"] {
        seed.git(&["init", "-q", &games.join(name).to_string_lossy()]);
    }
    let store = LibraryStore::load(dir.path().join("lib.json")).unwrap();
    add(&store, &games.join("a"), "Games");
    add(&store, &games.join("b"), "Games");
    std::fs::remove_dir_all(&games).unwrap();

    let scan = store
        .rescan_folder(&folder_id(&store, "Games"), DEFAULT_SCAN_DEPTH)
        .unwrap();
    assert!(scan.groups.is_empty());
    assert_eq!(scan.gone.len(), 2);

    let ids: Vec<String> = scan.gone.iter().map(|g| g.id.clone()).collect();
    let snap = store.apply_scan(&[], &ids).unwrap();
    assert!(snap.state.repos.is_empty());
    assert!(
        snap.state.folders.iter().any(|f| f.name == "Games"),
        "the emptied folder stays"
    );
    assert_eq!(snap.undo_action.as_deref(), Some("Remove 2 repositories"));
}

#[test]
fn rescan_refuses_folders_it_cannot_place_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let store = LibraryStore::load(dir.path().join("lib.json")).unwrap();
    store.create_folder("Empty", None).unwrap();
    let err = store
        .rescan_folder(&folder_id(&store, "Empty"), DEFAULT_SCAN_DEPTH)
        .unwrap_err();
    assert!(err.to_string().contains("no repositories"), "{err}");
    assert!(store.rescan_folder("f-nope", DEFAULT_SCAN_DEPTH).is_err());
}

#[test]
fn each_repo_is_added_once_and_summed_up() {
    let dir = tempfile::tempdir().unwrap();

    let repo_a = TestRepo::init();
    repo_a.write("a.txt", "hello").commit_all("initial");
    repo_a.git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/org/alpha.git",
    ]);

    let repo_b = TestRepo::init();
    repo_b.write("b.txt", "world").commit_all("first");
    let unity_dir = repo_b.path().join("ProjectSettings");
    std::fs::create_dir_all(&unity_dir).unwrap();
    std::fs::write(
        unity_dir.join("ProjectVersion.txt"),
        "m_EditorVersion: 6000.3.21f1\n",
    )
    .unwrap();
    repo_b.commit_all("add unity settings");
    repo_b.write("dirty.txt", "wip");
    repo_b.write("b.txt", "edited");

    let store = LibraryStore::load(dir.path().join("library.json")).unwrap();
    let snap = store
        .add_repos(&[
            AddRepoEntry {
                path: repo_a.path().to_string_lossy().into_owned(),
                folder_path: Some("Studio / Arcade".into()),
                name: Some("alpha".into()),
            },
            AddRepoEntry {
                path: repo_b.path().to_string_lossy().into_owned(),
                folder_path: Some("Studio / VR".into()),
                name: None,
            },
            // Duplicate with trailing slash should be ignored.
            AddRepoEntry {
                path: format!("{}/", repo_a.path().display()),
                folder_path: Some("Other".into()),
                name: None,
            },
        ])
        .unwrap();
    assert_eq!(snap.state.repos.len(), 2);
    assert_eq!(snap.state.folders.len(), 3); // Studio, Arcade, VR
    assert!(snap.undo_action.is_some());

    // Local-only summary refresh checks git + unity state accurately.
    let summaries = store.refresh_summaries(&[]).unwrap();
    assert_eq!(summaries.len(), 2);
    let sum_a = summaries
        .iter()
        .find(|s| s.host == HostKind::GitHub)
        .unwrap();
    assert!(!sum_a.missing);
    assert_eq!(sum_a.branch.as_deref(), Some("main"));
    assert_eq!(sum_a.dirty_count, 0);
    assert!(!sum_a.is_unity);

    let sum_b = summaries.iter().find(|s| s.is_unity).unwrap();
    assert!(!sum_b.missing);
    assert_eq!(sum_b.dirty_count, 2);
    assert_eq!(sum_b.untracked_count, 1);
}

#[test]
fn folders_and_pins_change_undo_and_outlive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let lib_file = dir.path().join("library.json");
    let repo = TestRepo::init();
    let store = LibraryStore::load(lib_file.clone()).unwrap();
    add(&store, repo.path(), "Studio / VR");
    let id_a = store.snapshot().unwrap().state.repos[0].id.clone();
    let vr_id = folder_id(&store, "VR");
    let studio_id = folder_id(&store, "Studio");

    assert!(
        store
            .move_folder(&studio_id, Some(vr_id.clone()), 0)
            .is_err()
    );

    let snap = store.pin_repo(&id_a, true).unwrap();
    assert!(
        snap.state
            .repos
            .iter()
            .find(|r| r.id == id_a)
            .unwrap()
            .pinned
    );

    assert!(store.rename_folder(&vr_id, "VR/AR").is_err());
    assert!(store.create_folder("VR/AR", None).is_err());
    let snap = store.rename_folder(&vr_id, "Virtual Reality").unwrap();
    assert!(
        snap.state
            .folders
            .iter()
            .any(|f| f.id == vr_id && f.name == "Virtual Reality")
    );

    let snap = store.delete_folder(&studio_id).unwrap();
    let vr = snap.state.folders.iter().find(|f| f.id == vr_id).unwrap();
    assert_eq!(vr.parent_id, None, "moved up to the top level");

    let tabs = OpenTabState {
        open_paths: vec!["C:/work/alpha".into()],
        active_path: Some("C:/work/alpha".into()),
    };
    store.save_tabs(tabs.clone()).unwrap();

    let undone = store.undo().unwrap();
    assert!(undone.state.folders.iter().any(|f| f.id == studio_id));
    assert_eq!(undone.state.tabs, tabs, "an undo leaves the tabs alone");

    let redone = store.redo().unwrap();
    assert!(!redone.state.folders.iter().any(|f| f.id == studio_id));

    let reloaded = LibraryStore::load(lib_file).unwrap().snapshot().unwrap();
    assert!(reloaded.state.repos[0].pinned);
    assert_eq!(reloaded.state.tabs, tabs);
}

#[test]
fn library_locate_missing_repo_and_scan_folder() {
    let dir = tempfile::tempdir().unwrap();
    let scan_root = dir.path().join("Work");
    let arcade = scan_root.join("arcade");
    std::fs::create_dir_all(&arcade).unwrap();

    // Create two repos under Work/arcade and one skipped node_modules/.git decoy.
    let r1 = TestRepo::init();
    r1.write("readme.md", "hi").commit_all("init");
    let dest_r1 = arcade.join("game-one");
    r1.git(&[
        "clone",
        "-q",
        &r1.path().to_string_lossy(),
        &dest_r1.to_string_lossy(),
    ]);

    let dest_r2 = arcade.join("game-two");
    r1.git(&[
        "clone",
        "-q",
        &r1.path().to_string_lossy(),
        &dest_r2.to_string_lossy(),
    ]);

    let ignored = scan_root.join("node_modules/fake-pkg");
    std::fs::create_dir_all(ignored.join(".git")).unwrap();

    let scan1 = scan_folder(&scan_root, &[], DEFAULT_SCAN_DEPTH).unwrap();
    assert_eq!(scan1.total_found, 2);
    assert_eq!(scan1.groups.len(), 1);
    assert_eq!(scan1.groups[0].suggested_folder, "Work / arcade");
    assert!(scan1.groups[0].repos.iter().all(|r| !r.already_in_library));

    // Add game-one, then verify scan marks it already_in_library and missing/locate works.
    let store = LibraryStore::load(dir.path().join("lib.json")).unwrap();
    let missing_path = dir.path().join("gone-repo");
    let added = store
        .add_repos(&[
            AddRepoEntry {
                path: dest_r1.to_string_lossy().into_owned(),
                folder_path: None,
                name: None,
            },
            AddRepoEntry {
                path: missing_path.to_string_lossy().into_owned(),
                folder_path: None,
                name: Some("gone".into()),
            },
        ])
        .unwrap();
    let missing_id = added
        .state
        .repos
        .iter()
        .find(|r| r.name == "gone")
        .unwrap()
        .id
        .clone();

    let sums = store
        .refresh_summaries(&[missing_path.to_string_lossy().into_owned()])
        .unwrap();
    assert!(sums[0].missing);

    let located = store
        .locate_repo(&missing_id, &dest_r2.to_string_lossy())
        .unwrap();
    let relocated = located
        .state
        .repos
        .iter()
        .find(|r| r.id == missing_id)
        .unwrap();
    assert_eq!(relocated.cached.as_ref().map(|c| c.missing), Some(false));

    let scan2 = scan_folder(
        &scan_root,
        &store.existing_paths().unwrap(),
        DEFAULT_SCAN_DEPTH,
    )
    .unwrap();
    assert!(scan2.groups[0].repos.iter().all(|r| r.already_in_library));
}

#[test]
fn lock_counts_are_kept_for_the_librarys_repos_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("first");
    let file = dir.path().join("library.json");
    let store = LibraryStore::load(file.clone()).unwrap();
    add(&store, repo.path(), "Work");

    let path = repo.path().to_str().unwrap();
    store.update_cached_locks(path, 3, Some(1000)).unwrap();
    store.update_cached_locks("C:/elsewhere", 9, None).unwrap();

    for store in [store, LibraryStore::load(file).unwrap()] {
        let repos = store.snapshot().unwrap().state.repos;
        assert_eq!(repos.len(), 1);
        let cached = repos[0].cached.as_ref().unwrap();
        assert_eq!(
            (cached.locks_held, cached.locks_checked_at),
            (3, Some(1000))
        );
        assert_eq!(cached.branch.as_deref(), Some("main"));
    }
}

#[test]
fn library_refreshes_150_repos() {
    let dir = tempfile::tempdir().unwrap();
    let template = TestRepo::init();
    template.write("README.md", "template\n").commit_all("init");

    let unity_template = TestRepo::init();
    unity_template
        .write("README.md", "unity\n")
        .write(
            "ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.3.21f1\n",
        )
        .commit_all("init unity");

    let mut entries = Vec::with_capacity(150);
    for i in 0..150 {
        let repo_dir = dir.path().join(format!("repo-{i:03}"));
        let src = if i % 5 == 0 {
            unity_template.path()
        } else {
            template.path()
        };
        copy_dir(src, &repo_dir);
        if i % 10 == 0 {
            std::fs::write(repo_dir.join("dirty.txt"), "wip\n").unwrap();
        }
        entries.push(AddRepoEntry {
            path: repo_dir.to_string_lossy().into_owned(),
            folder_path: Some(format!("Studio / Group {}", i / 30)),
            name: Some(format!("repo-{i:03}")),
        });
    }

    let store = LibraryStore::load(dir.path().join("library.json")).unwrap();
    store.add_repos(&entries).unwrap();

    let t = Instant::now();
    let sums = store.refresh_summaries(&[]).unwrap();
    let ms = t.elapsed().as_secs_f64() * 1000.0;

    assert_eq!(sums.len(), 150);
    assert_eq!(sums.iter().filter(|s| s.missing).count(), 0);
    assert_eq!(sums.iter().filter(|s| s.is_unity).count(), 30);
    assert_eq!(sums.iter().filter(|s| s.dirty_count > 0).count(), 15);
    println!("perf 150-repo library refresh: {ms:.1} ms");
}

#[test]
fn undo_preserves_cached_summary_and_delete_folder_normalizes_order_and_locate_keeps_custom_name() {
    let dir = tempfile::tempdir().unwrap();
    let store = LibraryStore::load(dir.path().join("library.json")).unwrap();
    let r1 = TestRepo::init();
    r1.write("a.txt", "a\n").commit_all("init");
    let r2 = TestRepo::init();
    r2.write("b.txt", "b\n").commit_all("init");

    store
        .add_repos(&[
            AddRepoEntry {
                path: r1.path().to_string_lossy().into_owned(),
                folder_path: Some("Parent".into()),
                name: Some("Custom One".into()),
            },
            AddRepoEntry {
                path: r2.path().to_string_lossy().into_owned(),
                folder_path: None,
                name: None,
            },
        ])
        .unwrap();

    store.refresh_summaries(&[]).unwrap();
    store.touch_repo(&r1.path().to_string_lossy()).unwrap();

    let snap_before_rename = store.snapshot().unwrap();
    let parent_id = snap_before_rename.state.folders[0].id.clone();
    let r1_id = snap_before_rename.state.repos[0].id.clone();
    let r2_id = snap_before_rename.state.repos[1].id.clone();

    // Moving to out-of-bounds same position is a no-op and must not push an undo step.
    let undo_before_noop = store.snapshot().unwrap().undo_action;
    let noop = store.move_repo(&r2_id, None, 99).unwrap();
    assert_eq!(noop.undo_action, undo_before_noop);

    // Rename folder, refresh summary afterwards, undo rename -> newer cache + last_opened survive!
    store.rename_folder(&parent_id, "Renamed").unwrap();
    r1.write("dirty.txt", "dirty\n");
    store.refresh_summaries(&[]).unwrap();
    let after_undo = store.undo().unwrap();
    let r1_after = after_undo
        .state
        .repos
        .iter()
        .find(|r| r.id == r1_id)
        .unwrap();
    assert_eq!(r1_after.cached.as_ref().unwrap().dirty_count, 1);
    assert!(r1_after.last_opened.is_some());

    // delete_folder normalizes order across re-parented repos.
    let after_del = store.delete_folder(&parent_id).unwrap();
    let mut orders: Vec<usize> = after_del
        .state
        .repos
        .iter()
        .filter(|r| r.folder_id.is_none())
        .map(|r| r.order)
        .collect();
    orders.sort_unstable();
    assert_eq!(orders, [0, 1]);

    // locate_repo preserves custom display name.
    let relocated = TestRepo::init();
    relocated.write("x.txt", "x\n").commit_all("init");
    let located = store
        .locate_repo(&r1_id, &relocated.path().to_string_lossy())
        .unwrap();
    assert_eq!(
        located
            .state
            .repos
            .iter()
            .find(|r| r.id == r1_id)
            .unwrap()
            .name,
        "Custom One"
    );
}

#[test]
fn two_gitguds_on_one_library_keep_each_other_s_changes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("library.json");
    let (a, b) = (
        LibraryStore::load(file.clone()).unwrap(),
        LibraryStore::load(file.clone()).unwrap(),
    );
    let repos = [TestRepo::init(), TestRepo::init(), TestRepo::init()];
    let tabs = |path: &Path| OpenTabState {
        open_paths: vec![path.to_string_lossy().into_owned()],
        active_path: None,
    };
    a.save_tabs(tabs(repos[0].path())).unwrap();
    add(&a, repos[0].path(), "One");
    add(&b, repos[1].path(), "Two");
    b.save_tabs(tabs(repos[1].path())).unwrap();
    add(&a, repos[2].path(), "Three");
    b.flush().unwrap();

    let saved = LibraryStore::load(file).unwrap().snapshot().unwrap().state;
    assert_eq!(saved.repos.len(), 3);
    assert_eq!(saved.folders.len(), 3);
    assert_eq!(
        saved.tabs,
        tabs(repos[1].path()),
        "the last to save its tabs"
    );
    let ids: std::collections::HashSet<_> = saved.repos.iter().map(|r| &r.id).collect();
    assert_eq!(ids.len(), 3);
    assert_eq!(
        a.snapshot().unwrap().state.tabs,
        tabs(repos[0].path()),
        "each keeps its own open tabs"
    );
}

#[test]
fn rescan_detects_missing_repo_even_inside_a_parent_git_repo() {
    let parent_repo = TestRepo::init();
    parent_repo.write("root.txt", "root\n").commit_all("root");
    let sub = parent_repo.path().join("packages/child");
    parent_repo.git(&["init", "-q", &sub.to_string_lossy()]);

    let dir = tempfile::tempdir().unwrap();
    let store = LibraryStore::load(dir.path().join("lib.json")).unwrap();
    add(&store, &sub, "Parent");
    std::fs::remove_dir_all(&sub).unwrap();

    let scan = store
        .rescan_folder(&folder_id(&store, "Parent"), DEFAULT_SCAN_DEPTH)
        .unwrap();
    assert_eq!(scan.gone.len(), 1);
}
