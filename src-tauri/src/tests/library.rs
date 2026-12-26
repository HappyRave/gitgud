use super::*;

#[test]
fn library_rescan_and_apply_through_ipc() {
    let ipc = Ipc::new();
    let seed = history();
    let root = tempfile::tempdir().unwrap();
    let (kept, gone, fresh) = (
        root.path().join("kept"),
        root.path().join("gone"),
        root.path().join("fresh"),
    );
    for p in [&kept, &gone] {
        seed.git(&["init", "-q", p.to_str().unwrap()]);
    }
    let entries: Vec<Value> = [&kept, &gone]
        .iter()
        .map(|p| json!({ "path": p, "folderPath": "Work", "name": null }))
        .collect();
    let snap = ipc
        .call(
            "library_mutate",
            json!({ "op": { "kind": "addRepos", "entries": entries } }),
        )
        .unwrap();
    let folder = snap["folders"][0]["id"].as_str().unwrap().to_owned();
    std::fs::remove_dir_all(&gone).unwrap();
    seed.git(&["init", "-q", fresh.to_str().unwrap()]);

    let paths: Vec<&Value> = snap["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["path"])
        .collect();
    let read = ipc
        .call("library_summaries", json!({ "paths": paths }))
        .unwrap();
    let missing: Vec<&Value> = read
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["missing"])
        .collect();
    assert_eq!(missing, [false, true]);

    let scan = ipc
        .call(
            "library_scan",
            json!({ "target": { "kind": "rescan", "folderId": folder } }),
        )
        .unwrap();
    assert_eq!(scan["gone"][0]["name"], "gone");
    let new: Vec<&Value> = scan["groups"][0]["repos"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["alreadyInLibrary"] == false)
        .collect();
    assert_eq!(new.len(), 1);
    assert_eq!(scan["groups"][0]["suggestedFolder"], "Work");

    let applied = ipc
        .call(
            "library_mutate",
            json!({
                "op": {
                    "kind": "applyScan",
                    "entries": [{ "path": new[0]["path"], "folderPath": "Work", "name": null }],
                    "removeIds": [scan["gone"][0]["id"]],
                },
            }),
        )
        .unwrap();
    let names: Vec<&str> = applied["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["kept", "fresh"]);
    assert_eq!(applied["undoAction"], "Rescan: add 1, remove 1");
}

#[test]
fn library_save_tabs_answers_at_once_and_saves_after_a_pause() {
    let ipc = Ipc::new();
    let file = ipc.library_dir.path().join("library.json");
    use crate::commands::library::TABS_PAUSE;
    use std::time::{Duration, Instant};
    let switches = Instant::now();
    let mut last = switches;
    let mut longest = Duration::ZERO;
    for active in ["C:/two", "C:/one", "C:/two", "C:/one", "C:/two"] {
        let tabs = json!({ "openPaths": ["C:/one", "C:/two"], "activePath": active });
        longest = longest.max(last.elapsed());
        last = Instant::now();
        let answer = ipc
            .call("library_save_tabs", json!({ "tabs": tabs }))
            .unwrap();
        assert_eq!(answer, Value::Null, "the Library isn't sent back");
        std::thread::sleep(Duration::from_millis(150));
    }
    // A machine busy enough to stretch a switch past the pause saves in between, rightly.
    if longest.max(last.elapsed()) < TABS_PAUSE {
        assert!(!file.exists(), "not while tabs are being switched");
    }
    assert!(
        last - switches > TABS_PAUSE,
        "the switches outlast one pause"
    );

    while !file.exists() {
        assert!(last.elapsed().as_secs() < 10, "never saved");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        last.elapsed() >= TABS_PAUSE,
        "a pause after the last switch"
    );
    let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(
        saved["tabs"],
        json!({ "openPaths": ["C:/one", "C:/two"], "activePath": "C:/two" })
    );
}

#[test]
fn library_scan_clone_and_fetch_many_through_ipc() {
    let ipc = Ipc::new();
    let origin = history();
    let bare_dir = tempfile::tempdir().unwrap();
    let bare = bare_dir.path().join("upstream.git");
    origin.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);

    let dest_root = tempfile::tempdir().unwrap();
    let cloned_dest = dest_root.path().join("cloned-app");
    let cloned_path = ipc
        .call(
            "clone_repo",
            json!({
                "url": bare.to_str().unwrap(),
                "dest": cloned_dest.to_str().unwrap(),
                "folderPath": "Studio / Games",
                "longPaths": true,
            }),
        )
        .unwrap();
    assert!(cloned_path.as_str().unwrap().ends_with("cloned-app"));

    let loaded = ipc.call("library_load", json!({})).unwrap();
    assert_eq!(loaded["repos"].as_array().unwrap().len(), 1);
    assert_eq!(loaded["folders"].as_array().unwrap().len(), 2);

    let scanned = ipc
        .call(
            "library_scan",
            json!({ "target": { "kind": "folder", "root": dest_root.path() } }),
        )
        .unwrap();
    assert_eq!(scanned["totalFound"], 1);

    // A library outside the app's folder never looks through this PC.
    let found = ipc.call("library_find_repos", json!({})).unwrap();
    assert_eq!(found, json!({ "places": [], "repos": [] }));
    assert!(
        scanned["groups"][0]["repos"][0]["alreadyInLibrary"]
            .as_bool()
            .unwrap()
    );

    let folder = ipc
        .call(
            "library_mutate",
            json!({ "op": { "kind": "createFolder", "name": "Tools", "parentId": null } }),
        )
        .unwrap();
    assert!(
        folder["folders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "Tools")
    );

    let undone = ipc
        .call("library_mutate", json!({ "op": { "kind": "undo" } }))
        .unwrap();
    assert!(
        !undone["folders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "Tools")
    );

    let redone = ipc
        .call("library_mutate", json!({ "op": { "kind": "redo" } }))
        .unwrap();
    assert!(
        redone["folders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "Tools")
    );

    origin
        .write("remote.txt", "from remote")
        .commit_all("new remote commit");
    origin.git(&["push", "-q", bare.to_str().unwrap(), "main"]);
    let sums = ipc
        .call("fetch_many", json!({ "paths": [cloned_path] }))
        .unwrap();
    assert_eq!(sums[0]["behind"], 1);
}
