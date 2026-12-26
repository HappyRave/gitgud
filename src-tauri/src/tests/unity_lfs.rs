use super::*;

#[test]
fn a_tga_is_served_as_a_png() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    // Minimal valid 1x1 32bpp uncompressed TGA
    let mut tga = vec![0u8; 22];
    tga[2] = 2;
    tga[12..14].copy_from_slice(&1u16.to_le_bytes());
    tga[14..16].copy_from_slice(&1u16.to_le_bytes());
    tga[16] = 32;
    tga[17] = 0x20;
    tga[18..22].copy_from_slice(&[0, 255, 0, 255]);
    std::fs::write(repo.path().join("tex.tga"), &tga).unwrap();
    let id = open(&ipc, &repo)["id"].clone();

    let r = protocol::respond(
        &ipc.app.state::<Session>(),
        &format!("http://gitgud.localhost/image?repo={id}&path=tex.tga&at=worktree"),
    );
    assert_eq!(r.status(), tauri::http::StatusCode::OK);
    assert_eq!(r.headers()[tauri::http::header::CONTENT_TYPE], "image/png");
    assert!(r.body().starts_with(b"\x89PNG\r\n\x1a\n"));
}

#[test]
fn bitbucket_has_no_locks_and_says_so_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    let attributes = "*.tga filter=lfs diff=lfs merge=lfs -text\n";
    repo.write(".gitattributes", attributes).commit_all("lfs");
    let url = "https://bitbucket.org/team/game.git";
    repo.git(&["remote", "add", "origin", url]);
    let id = open(&ipc, &repo)["id"].clone();

    let lfs = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["lfs"].take();
    assert_eq!(lfs["supportsLocks"], false);
    assert!(
        lfs["locksUnsupportedReason"]
            .as_str()
            .unwrap()
            .contains("Bitbucket Cloud")
    );
    for locked in [true, false] {
        let args = json!({ "id": id, "path": "tex.tga", "locked": locked });
        let refused = ipc.call("lfs_set_lock", args).unwrap_err();
        assert!(refused.to_string().contains("Bitbucket Cloud"), "{refused}");
    }
}

#[test]
fn a_unity_project_is_recognised_and_its_metas_paired_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write("Assets/Foo.cs", "class Foo {}")
    .write(
        "Assets/Foo.cs.meta",
        "fileFormatVersion: 2\nguid: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
    )
    .commit_all("unity init");

    repo.write("Temp/UnityLockfile", "")
        .write("Assets/Foo.cs", "class Foo { int x; }")
        .write(
            "Assets/Foo.cs.meta",
            "fileFormatVersion: 2\nguid: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\ntimeCreated: 2\n",
        )
        .write("Assets/Bar.cs", "class Bar {}");

    let id = open(&ipc, &repo)["id"].clone();

    let uinfo = {
        let _lock = std::fs::File::open(repo.path().join("Temp/UnityLockfile")).unwrap();
        #[cfg(not(windows))]
        let _ = _lock.try_lock();
        ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["unity"].take()
    };
    assert_eq!(uinfo["isUnity"], true);
    assert_eq!(uinfo["editorOpen"], true);
    assert_eq!(uinfo["editorVersion"], "6000.0.12f1");

    let issues = ipc.call("unity_meta_issues", json!({ "id": id })).unwrap();
    assert!(
        issues
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "missingMeta" && i["path"] == "Assets/Bar.cs")
    );

    // Staging Assets/Foo.cs via IPC auto-pairs Assets/Foo.cs.meta.
    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stage", "paths": ["Assets/Foo.cs"] } }),
    )
    .unwrap();
    let status = ipc.call("repo_state", json!({ "id": id })).unwrap()["status"].take();
    assert!(
        status["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["path"] == "Assets/Foo.cs.meta" && !e["index"].is_null())
    );

    // Unity has the project open, and only the last commit touches its assets.
    wait_for_stat_refresh(&ipc);
    repo.git(&["commit", "-q", "-m", "x"]);
    let touches = |range: &str| {
        let _lock = std::fs::File::open(repo.path().join("Temp/UnityLockfile")).unwrap();
        #[cfg(not(windows))]
        let _ = _lock.try_lock();
        ipc.call(
            "unity_check_open_assets",
            json!({ "id": id, "range": range }),
        )
        .unwrap()
    };
    assert_eq!(touches("HEAD~1..HEAD"), true);
    assert_eq!(touches("HEAD..HEAD"), false);
}

#[test]
fn unity_yaml_structural_diff_property_merge_and_integrity_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    let script_guid = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let base_prefab = format!(
        "%YAML 1.1\n--- !u!1 &10\nGameObject:\n  m_Name: Player\n--- !u!4 &11\nTransform:\n  m_GameObject: {{fileID: 10}}\n  m_Father: {{fileID: 0}}\n--- !u!114 &12\nMonoBehaviour:\n  m_GameObject: {{fileID: 10}}\n  m_Script: {{fileID: 11500000, guid: {script_guid}, type: 3}}\n  speed: 10\n"
    );
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write(
        "ProjectSettings/EditorSettings.asset",
        "m_SerializationMode: 2\n",
    )
    .write("Assets/Mover.cs", "class Mover {}")
    .write(
        "Assets/Mover.cs.meta",
        &format!("fileFormatVersion: 2\nguid: {script_guid}\n"),
    )
    .write("Assets/Player.prefab", &base_prefab)
    .commit_all("base prefab");

    let default_branch = repo
        .git(&["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_owned();

    let theirs_prefab = base_prefab.replace("speed: 10", "speed: 25");
    repo.git(&["checkout", "-b", "theirs"]);
    repo.write("Assets/Player.prefab", &theirs_prefab)
        .commit_all("theirs speed");

    repo.git(&["checkout", &default_branch]);
    let ours_prefab = base_prefab.replace("speed: 10", "speed: 15");
    repo.write("Assets/Player.prefab", &ours_prefab)
        .commit_all("ours speed");

    // Unstaged structural change before merge.
    let dirty_prefab = ours_prefab.replace("speed: 15", "speed: 18");
    repo.write("Assets/Player.prefab", &dirty_prefab);

    let id = open(&ipc, &repo)["id"].clone();

    let setup_before = ipc.call("unity_repo_setup", json!({ "id": id })).unwrap();
    assert_eq!(setup_before["isUnity"], true);
    assert_eq!(setup_before["forceTextOk"], true);
    assert!(
        !setup_before["gitignoreMissing"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let setup_after = ipc
        .call(
            "unity_repo_setup",
            json!({ "id": id, "apply": { "writeGitignore": true, "writeGitattributes": true } }),
        )
        .unwrap();
    assert!(
        setup_after["gitignoreMissing"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        setup_after["gitattributesMissing"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let wdiff = ipc
        .call(
            "unity_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "unstaged" }, "path": "Assets/Player.prefab" }),
        )
        .unwrap();
    assert_eq!(wdiff["modifiedProperties"], 1);
    assert_eq!(wdiff["objects"][0]["objectPath"], "Player");
    assert_eq!(wdiff["objects"][0]["component"], "Mover.cs");

    let head_sha = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let cdiff = ipc
        .call(
            "unity_diff",
            json!({ "id": id, "target": { "kind": "commit", "commit": head_sha }, "path": "Assets/Player.prefab" }),
        )
        .unwrap();
    assert_eq!(cdiff["objects"][0]["properties"][0]["after"], "15");

    // Restore clean working tree before triggering merge conflict.
    repo.git(&["checkout", "--", "Assets/Player.prefab"]);
    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "merge", "branch": "theirs" } }),
    )
    .unwrap();

    let offer = ipc
        .call(
            "property_merge_offer",
            json!({ "id": id, "path": "Assets/Player.prefab" }),
        )
        .unwrap();
    assert_eq!(
        offer,
        json!({ "kind": "ready", "yours": 0, "theirs": 0, "clashes": 1, "objects": 0 })
    );

    let table = ipc
        .call(
            "property_merge",
            json!({ "id": id, "path": "Assets/Player.prefab" }),
        )
        .unwrap();
    assert_eq!(table["rows"].as_array().unwrap().len(), 1);
    assert_eq!(table["rows"][0]["property"], "speed");
    assert_eq!(table["rows"][0]["source"], "clash");
    let row_id = table["rows"][0]["id"].clone();
    let picks = json!([{ "id": row_id, "choice": "custom", "value": "30" }]);

    let check = ipc
        .call(
            "property_merge_validate",
            json!({ "id": id, "path": "Assets/Player.prefab", "picks": picks, "draft": false }),
        )
        .unwrap();
    assert_eq!(check, json!({ "unresolved": 0, "issues": [] }));

    let draft = ipc
        .call(
            "property_merge_validate",
            json!({ "id": id, "path": "Assets/Player.prefab", "picks": picks, "draft": true }),
        )
        .unwrap();
    assert_eq!(draft, check);

    ipc.call(
        "resolve_conflict",
        json!({ "id": id, "path": "Assets/Player.prefab", "how": { "kind": "propertyMerge", "picks": picks } }),
    )
    .unwrap();
    let disk = std::fs::read_to_string(repo.path().join("Assets/Player.prefab")).unwrap();
    assert!(disk.contains("speed: 30"), "{disk}");

    let issues = ipc
        .call(
            "unity_post_merge_check",
            json!({ "id": id, "paths": ["Assets/Player.prefab"] }),
        )
        .unwrap();
    assert_eq!(issues.as_array().unwrap().len(), 0);
}

#[test]
fn a_partial_clone_downloads_the_build_scenes_and_every_shape() {
    let guid = |n: u8| format!("{n:032x}");
    let origin = TestRepo::init();
    origin.git(&["lfs", "install", "--local"]);
    origin
        .write(
            ".gitattributes",
            "*.png filter=lfs diff=lfs merge=lfs -text\n*.fbx filter=lfs diff=lfs merge=lfs -text\n",
        )
        .write("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 2022.3.0f1\n")
        .write(
            "ProjectSettings/EditorBuildSettings.asset",
            &format!(
                "EditorBuildSettings:\n  m_Scenes:\n  - enabled: 1\n    path: Assets/Main.unity\n    guid: {}\n",
                guid(1)
            ),
        )
        .write(
            "Assets/Main.unity",
            &format!(
                "%YAML 1.1\n--- !u!1 &1\nGameObject:\n  m_Ref: {{fileID: 2800000, guid: {}, type: 3}}\n",
                guid(2)
            ),
        )
        .write("Assets/Main.unity.meta", &format!("guid: {}\n", guid(1)))
        .write("Assets/Hull.png", "hull pixels")
        .write("Assets/Hull.png.meta", &format!("guid: {}\n", guid(2)))
        .write("Assets/Pack/Unused.png", "unused pixels")
        .write("Assets/Pack/Unused.png.meta", &format!("guid: {}\n", guid(3)))
        .write("Assets/Pack/Crate.fbx", "crate mesh")
        .write("Assets/Pack/Crate.fbx.meta", &format!("guid: {}\n", guid(4)))
        .commit_all("project");
    let bare_dir = tempfile::tempdir().unwrap();
    let bare = bare_dir.path().join("origin.git");
    origin.git(&["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
    origin.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    origin.git(&["push", "-q", "origin", "main"]);

    let ipc = Ipc::new();
    let dest_root = tempfile::tempdir().unwrap();
    let dest = dest_root.path().join("partial");
    ipc.call(
        "clone_repo",
        json!({
            "url": bare.to_str().unwrap(),
            "dest": dest.to_str().unwrap(),
            "longPaths": false,
            "lfsPartial": true,
        }),
    )
    .unwrap();

    let read = |p: &str| std::fs::read_to_string(dest.join(p)).unwrap();
    assert_eq!(
        read("Assets/Hull.png"),
        "hull pixels",
        "the build scene's texture"
    );
    assert_eq!(
        read("Assets/Pack/Crate.fbx"),
        "crate mesh",
        "every model's shape"
    );
    assert!(read("Assets/Pack/Unused.png").starts_with("version https://git-lfs"));
    let state: Value = serde_json::from_str(&read(".git/gitgud/lfs-partial.json")).unwrap();
    assert_eq!(
        state,
        json!({ "buildScenes": true, "scenes": [], "kept": [], "off": [], "lean": [], "seen": [] })
    );

    let id = ipc
        .call("open_repo", json!({ "path": dest.to_str().unwrap() }))
        .unwrap()["id"]
        .clone();
    let plan = ipc
        .call("lfs_partial_plan", json!({ "id": id, "state": null }))
        .unwrap();
    assert_eq!(plan["partial"], true);
    assert_eq!(plan["toDownload"], json!({ "bytes": 0, "files": 0 }));
    assert_eq!(plan["parts"]["cloud"]["files"], 1);
}

#[test]
fn partial_lfs_plans_applies_and_keeps_downloads_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.git(&["lfs", "install", "--local"]);
    repo.write(
        ".gitattributes",
        "*.png filter=lfs diff=lfs merge=lfs -text\n",
    )
    .write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write("Assets/Pack/Rock.png", "rock")
    .write(
        "Assets/Pack/Rock.png.meta",
        "fileFormatVersion: 2\nguid: 0000000000000000000000000000000a\n",
    )
    .commit_all("pack");
    let id = open(&ipc, &repo)["id"].clone();

    let plan = ipc
        .call("lfs_partial_plan", json!({ "id": id, "state": null }))
        .unwrap();
    assert_eq!(plan["partial"], false);
    assert_eq!(
        plan["state"],
        json!({ "buildScenes": true, "scenes": [], "kept": [], "off": [], "lean": [], "seen": [] })
    );
    assert_eq!(plan["total"], json!({ "bytes": 4, "files": 1 }));
    assert_eq!(plan["packs"][0]["path"], "Assets/Pack");
    assert_eq!(plan["packs"][0]["level"], "auto");
    assert_eq!(plan["files"][0]["part"], "cloud");

    // An older gitgud's state, without the R18 fields.
    let state = json!({ "buildScenes": true, "scenes": [], "kept": [] });
    let applied = ipc
        .call("lfs_partial_apply", json!({ "id": id, "state": state }))
        .unwrap();
    assert_eq!(applied["partial"], true);
    assert!(
        std::fs::read_to_string(repo.path().join("Assets/Pack/Rock.png"))
            .unwrap()
            .starts_with("version https://git-lfs")
    );

    let state = json!({ "buildScenes": true, "kept": ["Assets/Pack"] });
    let kept = ipc
        .call(
            "lfs_partial_update",
            json!({ "id": id, "state": state, "limit": null }),
        )
        .unwrap();
    assert_eq!(kept["downloaded"], json!({ "bytes": 4, "files": 1 }));
    assert_eq!(kept["plan"]["state"]["kept"], json!(["Assets/Pack"]));
    assert_eq!(kept["plan"]["packs"][0]["level"], "all");
    assert_eq!(
        std::fs::read_to_string(repo.path().join("Assets/Pack/Rock.png")).unwrap(),
        "rock"
    );
}

#[test]
fn lfs_fetch_object_ipc_handles_hydrated_and_invalid_oids() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("init");
    let id = open(&ipc, &repo)["id"].clone();

    let err = ipc
        .call(
            "lfs_fetch_object",
            json!({ "id": id, "oid": "bad", "size": 10 }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("invalid LFS oid"));

    let oid = "ef".repeat(32);
    let obj = repo.path().join(".git/lfs/objects/ef/ef").join(&oid);
    std::fs::create_dir_all(obj.parent().unwrap()).unwrap();
    std::fs::write(&obj, b"ok").unwrap();

    let downloaded = ipc
        .call(
            "lfs_fetch_object",
            json!({ "id": id, "oid": oid, "size": 2, "path": "Art/tex.dds" }),
        )
        .unwrap();
    assert_eq!(downloaded, json!(false));
}

#[test]
fn lfs_partial_save_seen_answers_over_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("init");
    let id = open(&ipc, &repo)["id"].clone();

    ipc.call(
        "lfs_partial_save_seen",
        json!({ "id": id, "seen": ["Assets/EXTERNAL_PACKS/PackA"] }),
    )
    .unwrap();
}
