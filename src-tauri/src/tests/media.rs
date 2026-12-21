use super::*;

#[test]
fn model_info_reads_the_fbx_material_remaps() {
    let repo = TestRepo::init();
    repo.write("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 6000.0.1f1\n")
        .write("Assets/boat.fbx", "fbx")
        .write(
            "Assets/boat.fbx.meta",
            "guid: 4444dddd000000000000000000000000\nModelImporter:\n  externalObjects:\n  - first:\n      type: UnityEngine:Material\n      assembly: UnityEngine.CoreModule\n      name: HullMat\n    second: {fileID: 2100000, guid: 3333cccc000000000000000000000000, type: 2}\n",
        )
        .write(
            "Assets/hull.mat",
            "--- !u!21 &2100000\nMaterial:\n  m_Name: Hull\n  m_Shader: {fileID: 46, guid: 0000000000000000f000000000000000, type: 0}\n",
        )
        .write("Assets/hull.mat.meta", "guid: 3333cccc000000000000000000000000\n")
        .commit_all("one");
    let ipc = Ipc::new();
    let id = open(&ipc, &repo)["id"].clone();
    let head = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    for version in [json!("worktree"), json!({ "commit": head })] {
        let info = ipc
            .call(
                "model_info",
                json!({ "id": id, "path": "Assets/boat.fbx", "version": version }),
            )
            .unwrap();
        assert_eq!(info["kind"], "fbx");
        assert_eq!(info["remaps"]["HullMat"], 0);
        assert_eq!(info["materials"][0]["shader"], "Standard");
        assert_eq!(info["materials"][0]["baseMap"], Value::Null);
        assert!(info["key"].is_string());
    }
    let unfetched = ipc
        .call(
            "model_info",
            json!({ "id": id, "path": "Assets/boat.fbx", "version": "worktree", "fetch": false }),
        )
        .unwrap();
    assert_eq!(unfetched["remaps"]["HullMat"], 0);
    let asset = ipc
        .call(
            "unity_asset_info",
            json!({ "id": id, "path": "Assets/hull.mat", "version": "head" }),
        )
        .unwrap();
    assert_eq!(asset["binary"], false);
    assert_eq!(asset["classId"], 21);
    let stamp = ipc
        .call("file_stamp", json!({ "id": id, "path": "Assets/hull.mat" }))
        .unwrap();
    assert_eq!(stamp.as_str().unwrap().len(), 16);
    let stats = ipc.call("cache_stats", json!({ "id": id })).unwrap();
    assert_eq!(stats["modelInfos"], 2);
    assert!(
        stats["guidIndexFile"]
            .as_str()
            .unwrap()
            .ends_with("guid-index")
    );
    let cleared = ipc
        .call("clear_cache", json!({ "id": id, "kind": "unity" }))
        .unwrap();
    assert_eq!(cleared["modelInfos"], 0);
    assert_eq!(cleared["guidIndexBytes"], 0);
    let previews = ipc
        .call("clear_cache", json!({ "id": id, "kind": "preview" }))
        .unwrap();
    ipc.call(
        "warm_textures",
        json!({ "id": id, "sides": [{ "version": "head", "paths": ["Assets/none.png"] }], "max": 1024, "bc": true }),
    )
    .unwrap();
    assert_eq!(previews["previewModels"], 0);
    assert_eq!(previews["previewBytes"], 0);
    assert!(
        previews["previewCachePath"]
            .as_str()
            .unwrap()
            .ends_with("cache")
    );
    let err = ipc
        .call(
            "model_info",
            json!({ "id": id, "path": "Assets/hull.mat", "version": "head" }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("not a 3D model"));
    let view = ipc
        .call(
            "material_view",
            json!({ "id": id, "path": "Assets/hull.mat", "version": "worktree" }),
        )
        .unwrap();
    assert_eq!(view["material"]["shader"], "Standard");
    assert_eq!(view["renderQueue"], Value::Null);
    let users = ipc
        .call(
            "asset_users",
            json!({ "id": id, "kind": "material", "path": "Assets/hull.mat", "version": "head" }),
        )
        .unwrap();
    assert_eq!(users, json!(["Assets/boat.fbx"]));
}

#[test]
fn clip_curves_compares_keys_and_finds_users() {
    let anim = |y: &str| {
        format!(
            "--- !u!74 &7400000\nAnimationClip:\n  m_Name: Bob\n  m_EditorCurves:\n  - curve:\n      m_Curve:\n      - time: 0\n        value: {y}\n        inSlope: 0\n        outSlope: 0\n    attribute: m_LocalPosition.y\n    path: Hull\n"
        )
    };
    let repo = TestRepo::init();
    repo.write("Bob.anim", &anim("0"))
        .write("Bob.anim.meta", "guid: a0000000000000000000000000000001\n")
        .commit_all("one");
    repo.write("Bob.anim", &anim("0.5"));
    let ipc = Ipc::new();
    let id = open(&ipc, &repo)["id"].clone();
    let c = ipc
        .call(
            "clip_curves",
            json!({ "id": id, "path": "Bob.anim", "before": "head", "after": "worktree" }),
        )
        .unwrap();
    assert_eq!(c["tracks"][0]["label"], "Position.y");
    assert_eq!(c["tracks"][0]["state"], "changed");
    assert_eq!(c["tracks"][0]["after"][0]["value"], 0.5);
    let users = ipc
        .call(
            "asset_users",
            json!({ "id": id, "kind": "clip", "path": "Bob.anim", "version": "worktree" }),
        )
        .unwrap();
    assert_eq!(users, json!([]));
}

#[test]
fn sprite_sheet_diffs_a_resliced_texture() {
    let meta = |w: u32| {
        format!(
            "TextureImporter:\n  spriteMode: 2\n  spriteSheet:\n    sprites:\n    - name: icon\n      rect: {{x: 0, y: 0, width: {w}, height: 32}}\n      pivot: {{x: 0.5, y: 0.5}}\n      border: {{x: 0, y: 0, z: 0, w: 0}}\n"
        )
    };
    let repo = TestRepo::init();
    repo.write("HUD.png", "png")
        .write("HUD.png.meta", &meta(32))
        .commit_all("one");
    repo.write("HUD.png.meta", &meta(40));
    let ipc = Ipc::new();
    let id = open(&ipc, &repo)["id"].clone();
    let s = ipc
        .call(
            "sprite_sheet",
            json!({ "id": id, "texture": "HUD.png", "before": "head", "after": "worktree" }),
        )
        .unwrap();
    assert_eq!(s["mode"], "multiple");
    assert_eq!(s["after"][0]["rect"], json!([0.0, 0.0, 40.0, 32.0]));
    assert_eq!(s["changes"][0]["kinds"], json!(["resized"]));
}

#[test]
fn video_info_reads_an_mp4() {
    let repo = TestRepo::init();
    std::fs::write(
        repo.path().join("intro.mp4"),
        gitgud_core::video::tiny_mp4(b"avc1", 1280, 720, 25, 4),
    )
    .unwrap();
    repo.commit_all("one");
    let ipc = Ipc::new();
    let id = open(&ipc, &repo)["id"].clone();
    let v = ipc
        .call(
            "video_info",
            json!({ "id": id, "path": "intro.mp4", "version": "head" }),
        )
        .unwrap();
    assert_eq!(v["codec"], "H.264");
    assert_eq!(
        (v["width"].clone(), v["height"].clone()),
        (json!(1280), json!(720))
    );
    assert_eq!(v["fps"], 25.0);
}

#[test]
fn data_tables_compares_rows_by_key() {
    let repo = TestRepo::init();
    repo.write("stats.csv", "id,speed\nskiff,12\ntug,7\n")
        .commit_all("one");
    repo.write("stats.csv", "id,speed\ntug,7\nskiff,13\n");
    let ipc = Ipc::new();
    let id = open(&ipc, &repo)["id"].clone();
    let d = ipc
        .call(
            "data_tables",
            json!({ "id": id, "path": "stats.csv", "before": "head", "after": "worktree" }),
        )
        .unwrap();
    assert_eq!(d["kind"], "CSV");
    let t = &d["tables"][0];
    assert_eq!(t["key"], "id");
    assert_eq!(t["changed"], 1);
    assert_eq!(t["rows"][1]["state"], "changed");
    assert_eq!(t["rows"][1]["cells"][1], json!(["12", "13"]));
    let alone = ipc
        .call(
            "data_tables",
            json!({ "id": id, "path": "stats.csv", "after": "head" }),
        )
        .unwrap();
    assert_eq!(alone["tables"][0]["rows"][0]["state"], "same");
}

#[test]
fn audio_info_reads_rate_length_and_loudness() {
    let repo = TestRepo::init();
    std::fs::write(
        repo.path().join("horn.wav"),
        gitgud_core::audio::sine_wav(48_000, 2, 1.0, 0.5),
    )
    .unwrap();
    repo.commit_all("one");
    let ipc = Ipc::new();
    let id = open(&ipc, &repo)["id"].clone();
    let info = ipc
        .call(
            "audio_info",
            json!({ "id": id, "path": "horn.wav", "version": "head" }),
        )
        .unwrap();
    assert_eq!(info["sampleRate"], 48_000);
    assert_eq!(info["channels"], 2);
    assert_eq!(info["frames"], 48_000);
    assert!(info["loudnessLufs"].is_number());
    assert_eq!(info["peaks"].as_array().unwrap().len(), 2);
}

#[test]
fn font_info_reads_each_version_and_refuses_what_isnt_a_font() {
    use gitgud_core::font::fixture::tiny_ttf;
    let repo = TestRepo::init();
    std::fs::write(
        repo.path().join("ui.ttf"),
        tiny_ttf(&[(0, 0), (250, 500), (500, 0)]),
    )
    .unwrap();
    repo.write("notes.ttf", "plain text").commit_all("one");
    std::fs::write(
        repo.path().join("ui.ttf"),
        tiny_ttf(&[(0, 0), (250, 600), (500, 0)]),
    )
    .unwrap();
    let ipc = Ipc::new();
    let id = open(&ipc, &repo)["id"].clone();
    let read = |version: Value| {
        ipc.call(
            "font_info",
            json!({ "id": id, "path": "ui.ttf", "version": version }),
        )
        .unwrap()
    };
    let (head, disk) = (read(json!("head")), read(json!("worktree")));
    assert_eq!(head["codepoints"], json!([0x41, 0x42]));
    assert_eq!(head["unitsPerEm"], 1000);
    assert_eq!(head["outlines"][0], disk["outlines"][0]);
    assert_ne!(head["outlines"][1], disk["outlines"][1]);
    let err = ipc
        .call(
            "font_info",
            json!({ "id": id, "path": "notes.ttf", "version": "head" }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("notes.ttf: not a font"));
}
