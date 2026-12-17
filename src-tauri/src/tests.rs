use super::*;
use gitgud_core::git;
use gitgud_core::launch::validate_external_url;
use gitgud_core::repo;
use gitgud_core::testing::TestRepo;
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::{InvokeRequest, WebviewWindow};

/// Invokes `cmd` through the real IPC path, with JSON args as the webview sends them.
struct Ipc {
    library_dir: tempfile::TempDir,
    app: tauri::App<MockRuntime>,
    webview: WebviewWindow<MockRuntime>,
}

impl Ipc {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = LibraryStore::load(dir.path().join("library.json")).unwrap();
        let app = app_with_library(mock_builder(), Some(store))
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        crate::commands::jobs::forward(app.handle());
        Self {
            library_dir: dir,
            app,
            webview,
        }
    }

    fn call(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "http://tauri.localhost".parse().unwrap(),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        };
        get_ipc_response(&self.webview, request).map(|body| body.deserialize().unwrap())
    }
}

fn history() -> TestRepo {
    let repo = TestRepo::init();
    repo.write("a.txt", "a").commit_all("first");
    repo.write("a.txt", "b").commit_all("second");
    repo.git(&["tag", "v1"]);
    repo
}

/// Opens `repo`, then waits for the index stat refresh the open may start, whose
/// `index.lock` would fail the test's next git command.
fn open(ipc: &Ipc, repo: &TestRepo) -> Value {
    let opened = ipc
        .call("open_repo", json!({ "path": repo.path() }))
        .unwrap();
    let session = ipc.app.state::<Session>();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while session.refreshing_index_stats() {
        assert!(
            std::time::Instant::now() < deadline,
            "the stat refresh never ended"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    opened
}

#[test]
fn blocking_work_runs_off_the_async_workers_and_a_panic_comes_back_as_an_error() {
    let ipc = Ipc::new();
    let handle = ipc.app.handle().clone();
    let on_worker = tauri::async_runtime::block_on(blocking(handle.clone(), |_| {
        Ok(std::thread::current().name().map(str::to_owned))
    }))
    .unwrap();
    assert_ne!(on_worker.as_deref(), Some("tokio-runtime-worker"));

    let err = tauri::async_runtime::block_on(blocking(handle, |_| -> Result<(), Error> {
        panic!("decoder blew up")
    }))
    .unwrap_err();
    assert!(err.to_string().contains("background task failed"), "{err}");
}

#[test]
fn change_stats_answer_over_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "b\nc\n").write("new.md", "1\n2\n");
    let id = open(&ipc, &repo)["id"].clone();

    let stats = ipc.call("repo_status_extras", json!({ "id": id })).unwrap()["changeStats"].take();
    let unstaged = stats["unstaged"].as_array().unwrap();
    let new = unstaged.iter().find(|s| s["path"] == "new.md").unwrap();
    assert_eq!(new["added"], 2);
    assert_eq!(new["eolOnly"], false);
    assert_eq!(stats["staged"], json!([]));

    let head = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let commit = ipc
        .call(
            "diff_stats",
            json!({ "id": id, "target": { "kind": "commit", "commit": head } }),
        )
        .unwrap();
    assert_eq!(commit[0]["path"], "a.txt");
    assert_eq!(commit[0]["added"], 1);

    repo.git(&["stash", "push", "-u"]);
    let stash = ipc
        .call(
            "diff_stats",
            json!({ "id": id, "target": { "kind": "stash", "index": 0 } }),
        )
        .unwrap();
    assert!(
        stash
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["path"] == "new.md")
    );
}

#[test]
fn stage_and_commit_still_answer_over_ipc() {
    let repo = history();
    repo.write("a.txt", "c");
    let ipc = Ipc::new();
    let id = open(&ipc, &repo)["id"].clone();
    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt"] } }),
    )
    .unwrap();
    ipc.call("commit", json!({ "id": id, "message": "third" }))
        .unwrap();
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "third");
}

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

#[test]
fn git_info_returns_path_and_dotted_version() {
    let info = Ipc::new().call("git_info", json!({})).unwrap();
    assert!(info["path"].as_str().unwrap().contains("git"));
    assert_eq!(info["version"].as_str().unwrap().split('.').count(), 3);
}

/// On Windows, Tauri's own file-drop handler swallows every HTML5 drag in the
/// webview (Library rows onto folders, history plan steps) unless it's off.
#[test]
fn the_window_leaves_drag_and_drop_to_the_page() {
    let conf: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    assert_eq!(conf["app"]["windows"][0]["dragDropEnabled"], false);
}

#[test]
fn the_text_size_is_set_within_bounds() {
    let ipc = Ipc::new();
    ipc.call("set_text_size", json!({ "percent": 120 }))
        .unwrap();
    let err = ipc
        .call("set_text_size", json!({ "percent": 500 }))
        .unwrap_err();
    assert!(err.to_string().contains("500 %"), "{err}");
}

#[test]
fn git_management_commands_answer_over_ipc() {
    let ipc = Ipc::new();
    let inv = ipc.call("git_inventory", json!({})).unwrap();
    assert!(inv["choice"]["mode"].is_string());
    assert!(inv["active"]["path"].as_str().unwrap().contains("git"));
    assert_eq!(inv["minGit"], "2.45.2");

    let err = ipc
        .call(
            "git_set_choice",
            json!({ "choice": { "mode": "custom", "path": "Z:/nowhere/git.exe" } }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("not a git executable"));

    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    let err = ipc
        .call("git_check_remote", json!({ "id": id }))
        .unwrap_err();
    assert!(err.to_string().contains("no remote"), "{err}");

    let err = ipc
        .call(
            "remote_repos",
            json!({ "host": "gitlab", "login": "saved" }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("unknown variant"), "{err}");
}

#[test]
fn remotes_and_ssh_answer_over_ipc() {
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::Listener;

    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    let (tx, rx) = mpsc::channel();
    ipc.app.listen_any(REPO_CHANGED, move |e| {
        let _ = tx.send(changed_id(e.payload()));
    });

    let added = ipc
        .call(
            "remote_mutate",
            json!({ "id": id, "op": { "kind": "add", "name": "origin", "url": "https://github.com/Max/boat.git" } }),
        )
        .unwrap();
    assert_eq!(added[0]["transport"], "https");
    assert_eq!(added[0]["swapped"], "git@github.com:Max/boat.git");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        id.to_string()
    );

    let set = ipc
        .call(
            "remote_mutate",
            json!({ "id": id, "op": { "kind": "setUrl", "name": "origin", "url": "git@github.com:Max/boat.git", "push": false } }),
        )
        .unwrap();
    assert_eq!(set[0]["transport"], "ssh");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        id.to_string()
    );

    let renamed = ipc
        .call(
            "remote_mutate",
            json!({ "id": id, "op": { "kind": "rename", "from": "origin", "to": "hub" } }),
        )
        .unwrap();
    assert_eq!(renamed[0]["name"], "hub");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        id.to_string()
    );

    let overview = ipc.call("ssh_overview", json!({ "id": id })).unwrap();
    let hosts = overview["hosts"].as_array().unwrap();
    let hub = hosts
        .iter()
        .find(|h| h["target"]["host"] == "github.com")
        .unwrap();
    assert_eq!(hub["remotes"], json!(["hub"]));

    let err = ipc
        .call(
            "ssh_configure",
            json!({ "op": { "kind": "useKey", "host": "github.com", "key": "../evil" } }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("isn't a key file name"), "{err}");
    let err = ipc
        .call(
            "ssh_test",
            json!({ "target": { "user": "git", "host": "github.com", "port": null }, "key": "a/b" }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("isn't a key file name"), "{err}");

    let removed = ipc
        .call(
            "remote_mutate",
            json!({ "id": id, "op": { "kind": "remove", "name": "hub" } }),
        )
        .unwrap();
    assert_eq!(removed, json!([]));
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        id.to_string()
    );
    assert_eq!(
        ipc.call("remote_list", json!({ "id": id })).unwrap(),
        json!([])
    );
}

#[test]
fn app_stats_and_repo_caches_answer_over_ipc() {
    let ipc = Ipc::new();
    ipc.call("app_stats", json!({})).unwrap();
    let stats = ipc.call("app_stats", json!({})).unwrap();
    assert!(stats["appBytes"].as_u64().unwrap() > 0, "{stats}");
    assert!(stats["cpu"].as_f64().unwrap() <= 100.0);

    let (open_repo, closed) = (history(), history());
    open(&ipc, &open_repo);
    let roots = json!([open_repo.path(), closed.path(), "Z:/gone"]);
    let caches = ipc.call("repo_caches", json!({ "roots": roots })).unwrap();
    assert_eq!(
        caches.as_array().unwrap().len(),
        2,
        "the missing one is left out"
    );
    assert_eq!(caches[0]["previewBytes"], 0);

    let cleared = ipc
        .call("clear_repo_caches", json!({ "root": closed.path() }))
        .unwrap();
    assert_eq!(cleared["unityBytes"], 0);
    let err = ipc
        .call("clear_repo_caches", json!({ "root": "Z:/gone" }))
        .unwrap_err();
    assert!(!err.to_string().is_empty());
}

#[test]
fn open_repo_returns_id_root_and_row_count() {
    let ipc = Ipc::new();
    let opened = open(&ipc, &history());
    assert_eq!(opened.as_object().unwrap().len(), 7);
    assert_eq!(opened["refsMoved"], false);
    assert_eq!(opened["state"]["status"]["entries"], json!([]));
    assert!(opened["id"].is_u64());
    assert!(opened["root"].is_string());
    assert_eq!(opened["rows"], 2);
    assert_eq!(opened["graphVersion"], 0);
    assert_eq!(opened["graphOrder"], "date");
}

#[test]
fn stage_unstage_and_commit_return_the_refreshed_repo() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "changed").write("new file.txt", "n");
    let id = open(&ipc, &repo)["id"].clone();
    let status =
        || ipc.call("repo_state", json!({ "id": id })).unwrap()["status"]["entries"].clone();

    let staged = ipc
        .call(
            "worktree_mutate",
            json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt", "new file.txt"] } }),
        )
        .unwrap();
    assert_eq!(staged["graphVersion"], 0, "staging leaves history alone");
    assert_eq!(status()[1]["index"], "added");

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "unstage", "paths": ["new file.txt"] } }),
    )
    .unwrap();
    assert_eq!(status()[1]["kind"], "untracked");

    let committed = ipc
        .call("commit", json!({ "id": id, "message": "via ipc" }))
        .unwrap();
    assert_eq!(committed["graphVersion"], 1);
    assert_eq!(
        committed["rows"], 4,
        "3 commits + the WIP row for new file.txt"
    );
    let rows = ipc
        .call("graph_rows", json!({ "id": id, "start": 0, "count": 2 }))
        .unwrap();
    assert_eq!(rows[0]["wip"], true);
    assert_eq!(rows[1]["subject"], "via ipc");
}

#[test]
fn graph_find_returns_matching_rows() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    assert_eq!(
        ipc.call("graph_find", json!({ "id": id, "query": "FIRST" }))
            .unwrap(),
        json!([1])
    );
    assert_eq!(
        ipc.call("graph_find", json!({ "id": id, "query": "v1" }))
            .unwrap(),
        json!([0])
    );
    let rows = ipc
        .call("graph_rows", json!({ "id": id, "start": 0, "count": 3 }))
        .unwrap();
    assert_eq!(
        ipc.call("graph_row_of", json!({ "id": id, "commit": rows[1]["id"] }))
            .unwrap(),
        json!(1)
    );
    assert_eq!(
        ipc.call("graph_row_of", json!({ "id": id, "commit": "abc" }))
            .unwrap(),
        json!(null)
    );
    let files = ipc
        .call(
            "graph_find",
            json!({ "id": id, "query": "TXT", "inFiles": true }),
        )
        .unwrap();
    assert!(!files.as_array().unwrap().is_empty(), "{files}");
}

#[test]
fn a_failed_commit_returns_gits_message() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    let err = ipc
        .call("commit", json!({ "id": id, "message": "nothing staged" }))
        .unwrap_err();
    assert_eq!(err["kind"], "nothingStaged");
    assert!(
        err["message"]
            .as_str()
            .unwrap()
            .contains("nothing to commit"),
        "{err}"
    );
}

#[test]
fn refresh_repo_picks_up_outside_commits() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    repo.write("a.txt", "outside").commit_all("outside");

    let refreshed = ipc.call("refresh_repo", json!({ "id": id })).unwrap();
    assert_eq!(refreshed["rows"], 3);
    assert_eq!(refreshed["graphVersion"], 1);
}

#[test]
fn set_graph_order_rebuilds_open_graphs() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();

    ipc.call("set_graph_order", json!({ "order": "ancestor" }))
        .unwrap();
    // Re-sorted by the command itself: the refresh finds the graph current.
    let refreshed = ipc.call("refresh_repo", json!({ "id": id })).unwrap();
    assert_eq!(refreshed["graphVersion"], 1);
    assert!(
        ipc.call("set_graph_order", json!({ "order": "sideways" }))
            .is_err()
    );
}

#[test]
fn commit_detail_and_file_diff_shapes() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    let head = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();

    let detail = ipc
        .call("commit_detail", json!({ "id": id, "commit": head }))
        .unwrap();
    assert_eq!(detail["subject"], "second");
    assert_eq!(detail["body"], "");
    assert_eq!(detail["author"]["email"], "tests@gitgud.invalid");
    assert!(detail["author"]["time"].is_i64());
    assert_eq!(detail["parents"].as_array().unwrap().len(), 1);
    assert_eq!(
        detail["files"],
        json!([{ "path": "a.txt", "change": "modified" }])
    );
    assert_eq!(detail["shortId"], &head[..7]);

    let diff = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "commit", "commit": head }, "path": "a.txt" }),
        )
        .unwrap();
    assert_eq!(
        diff,
        json!({
            "path": "a.txt",
            "binary": false,
            "hunks": [{
                "oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 1,
                "lines": [
                    { "kind": "removed", "old": 1, "new": null, "text": "a" },
                    { "kind": "added", "old": null, "new": 1, "text": "b" },
                ],
            }],
        })
    );
}

#[test]
fn worktree_diff_and_hunk_staging_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    let lines: String = (1..=30).map(|i| format!("l{i}\n")).collect();
    repo.write("f.txt", &lines).commit_all("init");
    repo.write(
        "f.txt",
        &lines.replace("l2\n", "two\n").replace("l28\n", "x\n"),
    );
    let id = open(&ipc, &repo)["id"].clone();

    let diff = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "unstaged" }, "path": "f.txt" }),
        )
        .unwrap();
    assert_eq!(diff["hunks"].as_array().unwrap().len(), 2);
    let first = &diff["hunks"][0];
    let hunk = json!({
        "oldStart": first["oldStart"], "oldLines": first["oldLines"],
        "newStart": first["newStart"], "newLines": first["newLines"],
    });

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stageHunk", "path": "f.txt", "hunk": hunk } }),
    )
    .unwrap();
    let staged = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "staged" }, "path": "f.txt" }),
        )
        .unwrap();
    assert_eq!(staged["hunks"].as_array().unwrap().len(), 1);

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "unstageHunk", "path": "f.txt", "hunk": hunk } }),
    )
    .unwrap();
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]).trim(), "");

    let stale = ipc
        .call(
            "worktree_mutate",
            json!({ "id": id, "action": { "kind": "stageHunk", "path": "f.txt", "hunk": { "oldStart": 9, "oldLines": 9, "newStart": 9, "newLines": 9 } } }),
        )
        .unwrap_err();
    assert_eq!(
        stale["message"],
        "f.txt changed since its diff was shown; look again and retry"
    );
}

#[test]
fn undo_and_redo_name_the_action() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "changed").write("b.txt", "new");
    let id = open(&ipc, &repo)["id"].clone();
    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt", "b.txt"] } }),
    )
    .unwrap();
    ipc.call(
        "commit",
        json!({ "id": id, "message": "Subject here\n\nbody" }),
    )
    .unwrap();

    let undone = ipc
        .call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } }),
        )
        .unwrap();
    assert_eq!(undone["action"], "Commit \"Subject here\"");
    assert!(undone["opened"]["graphVersion"].is_u64());
    assert_eq!(
        ipc.call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } })
        )
        .unwrap()["action"],
        "Stage 2 files"
    );
    assert_eq!(
        ipc.call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } })
        )
        .unwrap_err()["message"],
        "nothing to undo"
    );
    assert_eq!(
        ipc.call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "redo" } })
        )
        .unwrap()["action"],
        "Stage 2 files"
    );
}

#[test]
fn fetch_and_tag_ops_through_ipc_move_refs_and_report_task_progress() {
    use std::sync::{Arc, Mutex};
    use tauri::Listener;

    let ipc = Ipc::new();
    let local = history();
    let origin = tempfile::tempdir().unwrap();
    let bare = origin.path().join("o.git");
    local.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    local.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    ipc.app.listen_any(JOB, move |e| {
        sink.lock().unwrap().push(e.payload().to_owned());
    });
    let id = open(&ipc, &local)["id"].clone();
    assert_eq!(ipc.call("cancel_task", json!({ "id": id })).unwrap(), false);

    let opened = ipc.call("fetch", json!({ "id": id })).unwrap();

    assert_eq!(opened["graphVersion"], 1, "origin/main appeared");
    assert!(local.git_ok(&["rev-parse", "--verify", "-q", "origin/main"]));
    let fetch_jobs: Vec<Value> = events
        .lock()
        .unwrap()
        .iter()
        .map(|p| serde_json::from_str::<Value>(p).unwrap())
        .filter(|v| v["kind"] == "fetch")
        .collect();
    assert!(!fetch_jobs.is_empty());
    for v in &fetch_jobs {
        assert_eq!(v["repo"], id);
        if let Some(p) = v["progress"].as_object() {
            assert!(p["percent"].as_u64().unwrap() <= 100);
        }
    }

    events.lock().unwrap().clear();
    ipc.call(
        "tag_op",
        json!({ "id": id, "op": { "kind": "create", "name": "v2", "message": null } }),
    )
    .unwrap();
    ipc.call(
        "remote_tag_op",
        json!({ "id": id, "op": { "kind": "push", "remote": "origin", "name": "v2" } }),
    )
    .unwrap();
    assert!(
        local
            .git(&["ls-remote", "--tags", "origin"])
            .contains("refs/tags/v2")
    );
    ipc.call(
        "remote_tag_op",
        json!({ "id": id, "op": { "kind": "delete", "remote": "origin", "name": "v2" } }),
    )
    .unwrap();
    assert!(
        !local
            .git(&["ls-remote", "--tags", "origin"])
            .contains("refs/tags/v2")
    );
    let push_jobs: Vec<Value> = events
        .lock()
        .unwrap()
        .iter()
        .map(|p| serde_json::from_str::<Value>(p).unwrap())
        .filter(|v| v["kind"] == "push")
        .collect();
    assert!(!push_jobs.is_empty());

    let failed = ipc
        .call(
            "remote_tag_op",
            json!({ "id": id, "op": { "kind": "delete", "remote": "nowhere", "name": "v2" } }),
        )
        .unwrap_err();
    let job = ipc
        .call("jobs_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["state"] == "failed")
        .cloned()
        .unwrap();
    assert_eq!(failed["job"], job["id"], "the error names its job");
    assert!(failed["message"].as_str().unwrap().contains("nowhere"));
}

#[test]
fn discard_through_ipc_is_undoable() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "precious")
        .write("scratch.txt", "draft");
    let id = open(&ipc, &repo)["id"].clone();

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "discard", "paths": ["a.txt", "scratch.txt"] } }),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "b"
    );
    assert!(!repo.path().join("scratch.txt").exists());

    let undone = ipc
        .call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } }),
        )
        .unwrap();
    assert_eq!(undone["action"], "Discard 2 files");
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "precious"
    );
    assert_eq!(
        std::fs::read_to_string(repo.path().join("scratch.txt")).unwrap(),
        "draft"
    );
}

#[test]
fn op_log_and_restores_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "keep");
    let id = open(&ipc, &repo)["id"].clone();
    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "discard", "paths": ["a.txt"] } }),
    )
    .unwrap();

    let log = ipc.call("op_log", json!({ "id": id })).unwrap();
    let entry = &log[0];
    assert_eq!(entry["action"], "Discard a.txt");
    assert_eq!(entry["undone"], false);
    assert_eq!(entry["paths"], json!(["a.txt"]));
    assert!(entry["time"].is_i64());
    assert_eq!(entry.as_object().unwrap().len(), 5);

    ipc.call("restore_files", json!({ "id": id, "entry": entry["id"] }))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "keep"
    );

    let restored = ipc
        .call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "to", "entry": entry["id"] } }),
        )
        .unwrap();
    assert_eq!(restored["action"], "Discard a.txt");
}

#[test]
fn branches_and_checkout_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    repo.git(&["branch", "feature/x", "HEAD~1"]);
    let id = open(&ipc, &repo)["id"].clone();

    let branches = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["branches"].take();
    assert_eq!(
        branches["local"],
        json!([
            { "name": "feature/x", "current": false, "upstream": null, "ahead": 0, "behind": 0 },
            { "name": "main", "current": true, "upstream": null, "ahead": 0, "behind": 0 },
        ])
    );
    assert_eq!(branches["remotes"], json!([]));

    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "checkout", "branch": "feature/x" } }),
    )
    .unwrap();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "feature/x");
    let undone = ipc
        .call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } }),
        )
        .unwrap();
    assert_eq!(undone["action"], "Check out feature/x");

    let parent = repo.git(&["rev-parse", "HEAD~1"]).trim().to_owned();
    let options = ipc
        .call("checkout_options", json!({ "id": id, "commit": parent }))
        .unwrap();
    assert_eq!(
        options,
        json!([{ "kind": "switch", "branch": "feature/x" }])
    );
    repo.git(&["branch", "-f", "feature/x", "main"]);
    let options = ipc
        .call("checkout_options", json!({ "id": id, "commit": parent }))
        .unwrap();
    assert_eq!(options, json!([{ "kind": "detach", "commit": parent }]));
    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "checkoutOption", "option": options[0] } }),
    )
    .unwrap();
    assert_eq!(repo.git(&["rev-parse", "HEAD"]).trim(), parent);
}

#[test]
fn merge_with_conflicts_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n2\n3\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("a.txt", "1\ntheirs\n3\n").commit_all("theirs");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "1\nyours\n3\n").commit_all("yours");
    let id = open(&ipc, &repo)["id"].clone();

    assert_eq!(
        ipc.call(
            "predict_conflicts",
            json!({ "id": id, "op": { "kind": "merge", "branch": "other" } })
        )
        .unwrap(),
        json!(["a.txt"])
    );
    assert_eq!(
        ipc.call("repo_state", json!({ "id": id })).unwrap()["merge"],
        Value::Null
    );
    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "merge", "branch": "other" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("repo_state", json!({ "id": id })).unwrap()["merge"],
        json!({
            "theirs": "other",
            "message": "Merge branch 'other'\n\nConflicts resolved:\n- a.txt: resolved",
            "conflicts": [{ "path": "a.txt", "kind": "code", "lfs": false, "resolved": false }],
        })
    );
    assert_eq!(
        ipc.call("conflict_text", json!({ "id": id, "path": "a.txt" }))
            .unwrap(),
        json!({
            "finalNewline": true,
            "chunks": [
                { "kind": "same", "lines": ["1"] },
                { "kind": "conflict", "yours": ["yours"], "base": ["2"], "theirs": ["theirs"] },
                { "kind": "same", "lines": ["3"] },
            ],
        })
    );

    ipc.call(
        "resolve_conflict",
        json!({ "id": id, "path": "a.txt", "how": { "kind": "with", "content": "1\nyours\ntheirs\n3\n", "how": "use both" } }),
    )
    .unwrap();
    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "mergeCommit", "message": "Merge branch 'other'" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("repo_state", json!({ "id": id })).unwrap()["merge"],
        Value::Null
    );

    let repo2 = TestRepo::init();
    repo2.write("f.txt", "1\n").commit_all("base");
    repo2.git(&["checkout", "-q", "-b", "other"]);
    repo2.write("f.txt", "2\n").commit_all("theirs");
    repo2.git(&["checkout", "-q", "main"]);
    repo2.write("f.txt", "3\n").commit_all("yours");
    let id2 = open(&ipc, &repo2)["id"].clone();
    ipc.call(
        "repo_merge_op",
        json!({ "id": id2, "op": { "kind": "merge", "branch": "other" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("conflict_sides", json!({ "id": id2, "path": "f.txt" }))
            .unwrap(),
        json!({ "yours": { "size": 2, "lfs": false, "hydrated": true }, "theirs": { "size": 2, "lfs": false, "hydrated": true } })
    );
    ipc.call(
        "resolve_conflict",
        json!({ "id": id2, "path": "f.txt", "how": { "kind": "side", "side": "theirs" } }),
    )
    .unwrap();
    ipc.call(
        "repo_merge_op",
        json!({ "id": id2, "op": { "kind": "mergeAbort" } }),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo2.path().join("f.txt")).unwrap(),
        "3\n"
    );
}

#[test]
fn rebase_with_conflicts_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n2\n3\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("a.txt", "1\nF\n3\n").commit_all("f1");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "1\nM\n3\n").commit_all("m1");
    repo.git(&["checkout", "-q", "feature"]);
    let id = open(&ipc, &repo)["id"].clone();

    let plan = ipc
        .call("predict_rebase", json!({ "id": id, "onto": "main" }))
        .unwrap();
    assert_eq!(plan["commits"], 1);
    assert_eq!(plan["conflict"]["paths"], json!(["a.txt"]));
    assert_eq!(plan["conflict"]["subject"], "f1");

    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "rebase", "onto": "main" } }),
    )
    .unwrap();
    let state = ipc.call("repo_state", json!({ "id": id })).unwrap()["rebase"].take();
    assert_eq!(state["step"], 1);
    assert_eq!(state["total"], 1);
    assert_eq!(state["onto"], "main");
    assert_eq!(state["conflicts"][0]["path"], "a.txt");

    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "rebaseStep", "step": "abort" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("repo_state", json!({ "id": id })).unwrap()["rebase"],
        Value::Null
    );
}

#[test]
fn history_plan_preview_and_run_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("b.txt", "b\n").commit_all("Add b rgiht");
    repo.write("c.txt", "c\n").commit_all("Add c");
    repo.write("c.txt", "c2\n").commit_all("fixup! Add c");
    let id = open(&ipc, &repo)["id"].clone();

    let plan = ipc
        .call("history_plan", json!({ "id": id, "from": "HEAD~2" }))
        .unwrap();
    assert_eq!(plan["branch"], "feature");
    assert_eq!(plan["commits"][0]["action"], "fixup");
    assert_eq!(plan["commits"][2]["subject"], "Add b rgiht");
    let id_of = |i: usize| plan["commits"][i]["id"].clone();
    let steps = json!([
        { "id": id_of(0), "action": "fixup" },
        { "id": id_of(1), "action": "pick" },
        { "id": id_of(2), "action": "reword", "message": "Add b right" },
    ]);
    let args = json!({ "id": id, "onto": plan["base"], "base": plan["base"], "steps": steps });

    let preview = ipc.call("plan_preview", args.clone()).unwrap();
    assert_eq!(preview["rows"], 6);
    assert_eq!(preview["prediction"]["after"], 2);
    assert_eq!(preview["prediction"]["changed"], 0);
    assert_eq!(
        preview["prediction"]["steps"][2]["outcome"]["kind"],
        "clean"
    );
    let rows = ipc
        .call("preview_rows", json!({ "id": id, "start": 0, "count": 3 }))
        .unwrap();
    assert_eq!(rows[1]["subject"], "Add b right");
    assert_eq!(rows[1]["after"], "reworded");
    assert_eq!(rows[0]["layout"]["segments"][0]["stroke"], "dashed");
    assert_eq!(rows[2]["faded"], true);

    ipc.call(
        "history_edit",
        json!({
            "id": id,
            "op": { "kind": "runPlan", "onto": plan["base"], "base": plan["base"], "steps": steps, "updateRefs": false },
        }),
    )
    .unwrap();
    assert_eq!(
        repo.git(&["log", "--format=%s", "main..HEAD"]),
        "Add c\nAdd b right\n"
    );

    let tip = repo.git(&["rev-parse", "HEAD"]);
    ipc.call(
        "history_edit",
        json!({ "id": id, "op": { "kind": "rewordTip", "commit": tip.trim(), "subject": "Add c, smoothed" } }),
    )
    .unwrap();
    let tip = repo.git(&["rev-parse", "HEAD"]);
    ipc.call(
        "history_edit",
        json!({ "id": id, "op": { "kind": "quickEdit", "commit": tip.trim(), "action": "drop" } }),
    )
    .unwrap();
    assert_eq!(
        repo.git(&["log", "--format=%s", "main..HEAD"]),
        "Add b right\n"
    );
    let undone = ipc
        .call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } }),
        )
        .unwrap();
    assert_eq!(undone["action"], "Drop \"Add c, smoothed\"");
}

#[test]
fn predicted_conflicts_carry_the_file_with_markers() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n2\n3\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("a.txt", "1\nA\n3\n").commit_all("one");
    repo.write("a.txt", "1\nB\n3\n").commit_all("two");
    let id = open(&ipc, &repo)["id"].clone();
    let plan = ipc
        .call("history_plan", json!({ "id": id, "from": "HEAD~1" }))
        .unwrap();
    let steps = json!([
        { "id": plan["commits"][1]["id"], "action": "pick" },
        { "id": plan["commits"][0]["id"], "action": "pick" },
    ]);
    let preview = ipc
        .call(
            "plan_preview",
            json!({ "id": id, "onto": "main", "base": plan["base"], "steps": steps }),
        )
        .unwrap();
    let first = &preview["prediction"]["steps"][1];
    assert_eq!(first["step"], 1);
    assert_eq!(first["outcome"]["kind"], "conflict");
    assert_eq!(first["outcome"]["paths"], json!(["a.txt"]));
    let text = ipc
        .call(
            "predicted_file",
            json!({ "id": id, "tree": first["outcome"]["tree"], "path": "a.txt" }),
        )
        .unwrap();
    assert!(text.as_str().unwrap().contains("<<<<<<<"));
    assert_eq!(
        preview["prediction"]["steps"][0]["outcome"],
        json!({ "kind": "conflict", "paths": ["a.txt"], "tree": preview["prediction"]["steps"][0]["outcome"]["tree"] })
    );
}

#[test]
fn outside_changes_emit_repo_changed_with_the_id_and_the_count() {
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::Listener;

    let ipc = Ipc::new();
    let repo = history();
    let (tx, rx) = mpsc::channel();
    ipc.app.listen_any(REPO_CHANGED, move |event| {
        let _ = tx.send(serde_json::from_str::<Value>(event.payload()).unwrap());
    });
    let id = open(&ipc, &repo)["id"].clone();
    std::thread::sleep(Duration::from_millis(100));

    repo.write("a.txt", "edited outside")
        .write("new.txt", "new");

    let payload = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("repo-changed");
    assert_eq!(payload, json!({ "id": id, "changes": 2 }));
}

/// The repo id a `repo-changed` payload names, as `Value::to_string` writes it.
fn changed_id(payload: &str) -> String {
    serde_json::from_str::<Value>(payload).unwrap()["id"].to_string()
}

#[test]
fn a_write_that_fails_after_moving_something_emits_repo_changed() {
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::Listener;

    let ipc = Ipc::new();
    let repo = history();
    repo.git(&["branch", "other"]);
    repo.write(".git/hooks/post-checkout", "#!/bin/sh\nexit 1\n");
    let id = open(&ipc, &repo)["id"].clone();
    std::thread::sleep(Duration::from_millis(300));
    let (tx, rx) = mpsc::channel();
    ipc.app.listen_any(REPO_CHANGED, move |event| {
        let _ = tx.send(changed_id(event.payload()));
    });

    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "checkout", "branch": "other" } }),
    )
    .unwrap_err();

    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "other");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        id.to_string()
    );
}

// `guarded`, `blocking` and the font reader turn a reader's panic into an error.
#[test]
fn release_builds_unwind_so_a_caught_panic_does_not_end_the_app() {
    let manifest = include_str!("../../Cargo.toml");
    assert!(!manifest.contains("panic ="), "{manifest}");
}

#[test]
fn open_repo_rejects_a_plain_folder_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let err = Ipc::new()
        .call("open_repo", json!({ "path": dir.path() }))
        .unwrap_err();
    assert_eq!(err["kind"], "notARepo");
    assert!(
        err["message"]
            .as_str()
            .unwrap()
            .ends_with("is not inside a git repository"),
        "{err}"
    );
}

#[test]
fn repo_state_reads_status_conflicts_and_undo_labels_in_one_call() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "dirty");
    let id = open(&ipc, &repo)["id"].clone();

    let state = ipc.call("repo_state", json!({ "id": id })).unwrap();
    assert_eq!(state["status"]["entries"][0]["path"], "a.txt");
    assert_eq!(state["merge"], json!(null));
    assert_eq!(state["rebase"], json!(null));
    assert_eq!(state["sequencer"], json!(null));
    assert_eq!(state["undo"], json!(null));

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt"] } }),
    )
    .unwrap();
    let state = ipc.call("repo_state", json!({ "id": id })).unwrap();
    assert_eq!(state["undo"], "Stage a.txt");
    assert_eq!(state["redo"], json!(null));

    ipc.call(
        "revert_op",
        json!({ "id": id, "target": { "kind": "undo" } }),
    )
    .unwrap();
    let state = ipc.call("repo_state", json!({ "id": id })).unwrap();
    assert_eq!(state["undo"], json!(null));
    assert_eq!(state["redo"], "Stage a.txt");
}

#[test]
fn repo_status_by_id() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "dirty").write("new.txt", "n");
    let id = open(&ipc, &repo)["id"].clone();

    let status = ipc.call("repo_state", json!({ "id": id })).unwrap()["status"].take();
    assert_eq!(status["head"], json!({ "kind": "branch", "name": "main" }));
    assert_eq!(
        status["entries"],
        json!([
            { "path": "a.txt", "kind": "tracked", "index": null, "worktree": "modified" },
            { "path": "new.txt", "kind": "untracked", "index": null, "worktree": null },
        ])
    );
}

#[test]
fn graph_rows_shape() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();

    let rows = ipc
        .call("graph_rows", json!({ "id": id, "start": 0, "count": 10 }))
        .unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let head = repo.git(&["rev-parse", "HEAD"]);
    assert_eq!(
        rows[0],
        json!({
            "id": head.trim(),
            "shortId": &head.trim()[..7],
            "subject": "second",
            "author": "gitgud tests",
            "time": rows[0]["time"],
            "labels": [
                { "kind": "branch", "name": "main", "current": true },
                { "kind": "tag", "name": "v1" },
            ],
            "wip": false,
            "after": null,
            "faded": false,
            "place": "straight",
            "parentPlace": "first",
            "layout": {
                "node": 0,
                "segments": [{ "from": 0, "to": 0, "part": "bottom" }],
                "overflow": false,
            },
        })
    );
    assert!(rows[0]["time"].as_i64().unwrap() > 1_700_000_000);
}

#[test]
fn closed_and_unknown_ids_fail_with_a_message() {
    let ipc = Ipc::new();
    let id = open(&ipc, &history())["id"].clone();
    ipc.call("close_repo", json!({ "id": id })).unwrap();

    let err = ipc
        .call("graph_rows", json!({ "id": id, "start": 0, "count": 1 }))
        .unwrap_err();
    assert_eq!(err["message"], format!("repository {id} is not open"));
    assert!(ipc.call("repo_state", json!({ "id": 4242 })).is_err());
}

#[test]
fn launch_path_is_null_without_gitgud_open() {
    assert_eq!(
        Ipc::new().call("launch_path", json!({})).unwrap(),
        Value::Null
    );
}

#[test]
fn branch_ops_commit_options_reset_and_stash_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();

    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "create", "name": "feat/a", "at": null, "checkout": true } }),
    )
    .unwrap();
    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "rename", "old": "feat/a", "new": "feat/b" } }),
    )
    .unwrap();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "feat/b");

    repo.write("one.txt", "only me");
    ipc.call(
        "stash_op",
        json!({ "id": id, "op": { "kind": "files", "message": null, "paths": ["one.txt"] } }),
    )
    .unwrap();
    ipc.call(
        "stash_op",
        json!({ "id": id, "op": { "kind": "pop", "index": 0 } }),
    )
    .unwrap();
    ipc.call(
        "ignore_path",
        json!({ "id": id, "path": "one.txt", "scope": "extension" }),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join(".gitignore")).unwrap(),
        "*.txt\n"
    );
    ipc.call(
        "revert_op",
        json!({ "id": id, "target": { "kind": "undo" } }),
    )
    .unwrap();

    repo.write("a.txt", "stash me");
    ipc.call(
        "stash_op",
        json!({ "id": id, "op": { "kind": "save", "message": "wip", "includeUntracked": false } }),
    )
    .unwrap();
    let list = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["stashes"].take();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["message"], "wip");
    let detail = ipc
        .call("stash_detail", json!({ "id": id, "index": 0 }))
        .unwrap();
    assert_eq!(detail["files"][0]["path"], "a.txt");
    let diff = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "stash", "index": 0 }, "path": "a.txt" }),
        )
        .unwrap();
    assert!(!diff["hunks"].as_array().unwrap().is_empty());
    ipc.call(
        "stash_op",
        json!({ "id": id, "op": { "kind": "pop", "index": 0 } }),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "stash me"
    );

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt"] } }),
    )
    .unwrap();
    ipc.call(
        "commit",
        json!({ "id": id, "message": "signed", "amend": false, "signoff": true, "noVerify": true }),
    )
    .unwrap();
    assert!(
        ipc.call("head_commit_message", json!({ "id": id }))
            .unwrap()
            .as_str()
            .unwrap()
            .contains("Signed-off-by:")
    );
    let prev = repo.git(&["rev-parse", "HEAD~1"]).trim().to_owned();
    ipc.call("reset", json!({ "id": id, "target": prev, "mode": "hard" }))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "b"
    );

    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "checkout", "branch": "main" } }),
    )
    .unwrap();
    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "delete", "name": "feat/b", "force": false } }),
    )
    .unwrap();
}

#[test]
fn pull_push_sequencer_and_pr_url_through_ipc() {
    let ipc = Ipc::new();
    let local = history();
    let origin = tempfile::tempdir().unwrap();
    let bare = origin.path().join("o.git");
    local.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    local.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    local.git(&["fetch", "-q", "origin"]);
    local.git(&["branch", "-q", "--set-upstream-to=origin/main", "main"]);
    local.git(&["remote", "add", "gh", "git@github.com:HappyRave/gitgud.git"]);
    let id = open(&ipc, &local)["id"].clone();

    let pulled = ipc
        .call(
            "pull",
            json!({ "id": id, "strategy": "auto", "remember": false }),
        )
        .unwrap();
    assert_eq!(pulled["outcome"]["kind"], "upToDate");

    let info = ipc
        .call("push_info", json!({ "id": id, "remote": "origin" }))
        .unwrap();
    assert_eq!(info["branch"], "main");
    assert_eq!(info["remote"], "origin");

    local.write("p.txt", "p").commit_all("pushable");
    ipc.call(
        "push",
        json!({ "id": id, "remote": "origin", "branch": "main", "remoteBranch": "main", "setUpstream": false, "forceWithLease": false, "unlock": [] }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("push_info", json!({ "id": id, "remote": "gh" }))
            .unwrap()["prUrl"],
        "https://github.com/HappyRave/gitgud/pull/new/main"
    );
    assert!(validate_external_url("https://github.com/a/b").is_ok());
    assert!(validate_external_url("javascript:alert(1)").is_err());

    // Sequencer IPC: conflicting cherry-pick -> resolve -> continue.
    local.git(&["checkout", "-q", "-b", "other"]);
    local.write("a.txt", "theirs\n").commit_all("theirs");
    let target = local.git(&["rev-parse", "HEAD"]).trim().to_owned();
    local.git(&["checkout", "-q", "main"]);
    local.write("a.txt", "ours\n").commit_all("ours");
    assert_eq!(
        ipc.call(
            "predict_conflicts",
            json!({ "id": id, "op": { "kind": "cherryPick", "commit": target } })
        )
        .unwrap(),
        json!(["a.txt"])
    );
    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "cherryPick", "commit": target } }),
    )
    .unwrap();
    let state = ipc.call("repo_state", json!({ "id": id })).unwrap()["sequencer"].take();
    assert_eq!(state["kind"], "cherryPick");
    ipc.call(
        "resolve_conflict",
        json!({ "id": id, "path": "a.txt", "how": { "kind": "with", "content": "merged\n", "how": "edit" } }),
    )
    .unwrap();
    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "sequencerStep", "step": "continue" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("repo_state", json!({ "id": id })).unwrap()["sequencer"],
        Value::Null
    );
}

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
    for active in ["C:/two", "C:/one", "C:/two", "C:/one", "C:/two"] {
        let tabs = json!({ "openPaths": ["C:/one", "C:/two"], "activePath": active });
        last = Instant::now();
        let answer = ipc
            .call("library_save_tabs", json!({ "tabs": tabs }))
            .unwrap();
        assert_eq!(answer, Value::Null, "the Library isn't sent back");
        std::thread::sleep(Duration::from_millis(150));
    }
    assert!(!file.exists(), "not while tabs are being switched");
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

#[test]
fn line_staging_whitespace_diff_and_config_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("f.txt", "one\ntwo\nthree\nfour\n")
        .commit_all("base");
    let id = open(&ipc, &repo)["id"].clone();

    repo.write("f.txt", "one\n  two  \nthree changed\nfour\n");

    let ws_on = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "unstaged" }, "path": "f.txt", "ignoreWhitespace": false }),
        )
        .unwrap();
    let ws_lines = ws_on["hunks"][0]["lines"].as_array().unwrap();
    assert!(ws_lines.iter().any(|l| l["text"] == "  two  "));

    let ws_off = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "unstaged" }, "path": "f.txt", "ignoreWhitespace": true }),
        )
        .unwrap();
    let ws_off_lines = ws_off["hunks"][0]["lines"].as_array().unwrap();
    assert!(!ws_off_lines.iter().any(|l| l["text"] == "  two  "));
    assert!(ws_off_lines.iter().any(|l| l["text"] == "three changed"));

    let hunk = &ws_on["hunks"][0];
    let select_hunk = json!({
        "oldStart": hunk["oldStart"],
        "oldLines": hunk["oldLines"],
        "newStart": hunk["newStart"],
        "newLines": hunk["newLines"],
    });
    let changed_three: Vec<usize> = ws_lines
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            (l["kind"] == "removed" && l["text"] == "three")
                || (l["kind"] == "added" && l["text"] == "three changed")
        })
        .map(|(i, _)| i)
        .collect();
    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stageLines", "path": "f.txt", "select": { "hunk": select_hunk, "lines": changed_three } } }),
    )
    .unwrap();

    let staged = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "staged" }, "path": "f.txt" }),
        )
        .unwrap();
    let staged_lines = staged["hunks"][0]["lines"].as_array().unwrap();
    assert!(staged_lines.iter().any(|l| l["text"] == "three changed"));
    assert!(!staged_lines.iter().any(|l| l["text"] == "  two  "));

    let staged_hunk = &staged["hunks"][0];
    let staged_three_added: Vec<usize> = staged_lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l["kind"] == "added" && l["text"] == "three changed")
        .map(|(i, _)| i)
        .collect();
    ipc.call(
        "worktree_mutate",
        json!({
            "id": id,
            "action": {
                "kind": "unstageLines",
                "path": "f.txt",
                "select": {
                    "hunk": {
                        "oldStart": staged_hunk["oldStart"],
                        "oldLines": staged_hunk["oldLines"],
                        "newStart": staged_hunk["newStart"],
                        "newLines": staged_hunk["newLines"],
                    },
                    "lines": staged_three_added,
                },
            },
        }),
    )
    .unwrap();

    let unstaged_after = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "unstaged" }, "path": "f.txt" }),
        )
        .unwrap();
    assert!(
        unstaged_after["hunks"][0]["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["text"] == "three changed")
    );

    let uh = &unstaged_after["hunks"][0];
    let discard_idx: Vec<usize> = uh["lines"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, l)| l["kind"] == "added" && l["text"] == "three changed")
        .map(|(i, _)| i)
        .collect();
    ipc.call(
        "worktree_mutate",
        json!({
            "id": id,
            "action": {
                "kind": "discardLines",
                "path": "f.txt",
                "select": {
                    "hunk": {
                        "oldStart": uh["oldStart"],
                        "oldLines": uh["oldLines"],
                        "newStart": uh["newStart"],
                        "newLines": uh["newLines"],
                    },
                    "lines": discard_idx,
                },
            },
        }),
    )
    .unwrap();
    ipc.call(
        "revert_op",
        json!({ "id": id, "target": { "kind": "undo" } }),
    )
    .unwrap();
    assert!(
        std::fs::read_to_string(repo.path().join("f.txt"))
            .unwrap()
            .contains("three changed")
    );

    ipc.call(
        "config_set_identity",
        json!({ "id": id, "name": "Alice Test", "email": "alice@example.com" }),
    )
    .unwrap();
    let ident = ipc
        .call("config_get_identity", json!({ "id": id }))
        .unwrap();
    assert_eq!(ident["userName"], "Alice Test");
    assert_eq!(ident["userEmail"], "alice@example.com");
}

#[test]
fn unity_lfs_and_tga_through_ipc() {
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

    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write(
        ".gitattributes",
        "*.tga filter=lfs diff=lfs merge=lfs -text\n",
    )
    .write("Assets/Foo.cs", "class Foo {}")
    .write(
        "Assets/Foo.cs.meta",
        "fileFormatVersion: 2\nguid: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
    )
    .commit_all("unity init");
    repo.git(&[
        "remote",
        "add",
        "origin",
        "https://bitbucket.org/team/game.git",
    ]);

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

    let lfs = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["lfs"].take();
    assert_eq!(lfs["supportsLocks"], false);
    assert!(
        lfs["locksUnsupportedReason"]
            .as_str()
            .unwrap()
            .contains("Bitbucket Cloud")
    );

    // TGA image protocol decodes and serves as image/png.
    let r = images::respond(
        &ipc.app.state::<Session>(),
        &format!(
            "http://gitgud.localhost/image?repo={}&path=tex.tga&at=worktree",
            id.as_u64().unwrap()
        ),
    );
    assert_eq!(r.status(), tauri::http::StatusCode::OK);
    assert_eq!(r.headers()[tauri::http::header::CONTENT_TYPE], "image/png");
    assert!(r.body().starts_with(b"\x89PNG\r\n\x1a\n"));
}

#[test]
fn tags_blame_reflog_and_commit_graph_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("notes.txt", "alpha\nbeta\ngamma\n")
        .commit_all("add notes");

    let id = open(&ipc, &repo)["id"].clone();

    ipc.call(
        "tag_op",
        json!({ "id": id, "op": { "kind": "create", "name": "v0.1.0", "message": "release 0.1" } }),
    )
    .unwrap();
    let listed = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["tags"].take();
    let arr = listed.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["name"], "v0.1.0");
    assert_eq!(arr[0]["annotated"], true);
    assert_eq!(arr[0]["message"], "release 0.1");

    let hist = ipc
        .call("file_history", json!({ "id": id, "path": "notes.txt" }))
        .unwrap();
    assert_eq!(hist.as_array().unwrap().len(), 1);
    assert_eq!(hist[0]["subject"], "add notes");

    let blame = ipc
        .call("blame_file", json!({ "id": id, "path": "notes.txt" }))
        .unwrap();
    assert_eq!(blame.as_array().unwrap().len(), 3);
    assert_eq!(blame[1]["text"], "beta");

    let reflog = ipc.call("outside_reflog", json!({ "id": id })).unwrap();
    assert!(!reflog.as_array().unwrap().is_empty());

    let stats = ipc
        .call("op_log_maintenance", json!({ "id": id, "prune": false }))
        .unwrap();
    assert_eq!(stats["entryCount"], 0);
    let pruned = ipc
        .call("op_log_maintenance", json!({ "id": id, "prune": true }))
        .unwrap();
    assert_eq!(pruned["entryCount"], 0);

    // Opening writes one in the background; the command rewrites it whole either way.
    ipc.call("write_commit_graph", json!({ "id": id })).unwrap();
    assert_eq!(
        ipc.call("has_commit_graph", json!({ "id": id })).unwrap(),
        true
    );

    ipc.call(
        "tag_op",
        json!({ "id": id, "op": { "kind": "delete", "name": "v0.1.0" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["tags"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn launching_refuses_paths_outside_the_repo_and_reports_the_tools() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    let root = repo.path().to_str().unwrap();
    let tools = ipc.call("launch_tools", json!({})).unwrap();
    for key in [
        "windowsTerminal",
        "gitBash",
        "vsCode",
        "rider",
        "visualStudio",
    ] {
        assert!(tools[key].is_boolean(), "{key}: {tools}");
    }
    for target in [
        json!({ "kind": "reveal" }),
        json!({ "kind": "terminal", "terminal": "powerShell" }),
        json!({ "kind": "editor", "editor": { "kind": "vsCode" } }),
    ] {
        let err = ipc
            .call(
                "launch_in_repo",
                json!({ "root": root, "path": "../outside", "target": target }),
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("isn't inside the repository"),
            "{target}: {err}"
        );
    }
    let err = ipc
        .call(
            "launch_in_repo",
            json!({ "root": root, "path": null, "target": { "kind": "editor", "editor": { "kind": "custom", "program": "" } } }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("Settings › Tools"), "{err}");
    let err = ipc
        .call(
            "launch_in_repo",
            json!({ "root": "C:/no/such/folder", "path": null, "target": { "kind": "reveal" } }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("isn't a folder on disk"), "{err}");
}

#[test]
fn compares_two_branches_and_takes_a_file_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "Feature"]);
    repo.write("a.txt", "feature\n").commit_all("feature: a");
    repo.git(&["checkout", "-q", "main"]);
    let id = open(&ipc, &repo)["id"].clone();
    let main = json!({ "kind": "rev", "rev": "main" });
    let feature = json!({ "kind": "rev", "rev": "Feature" });

    let c = ipc
        .call(
            "compare",
            json!({ "id": id, "a": main, "b": feature, "mode": "brings" }),
        )
        .unwrap();
    assert_eq!(c["mode"], "brings");
    assert_eq!(
        c["files"],
        json!([{ "path": "a.txt", "change": "modified" }])
    );
    assert_eq!(c["onlyB"]["count"], 1);
    assert_eq!(c["onlyB"]["commits"][0]["subject"], "feature: a");
    assert_eq!(
        ipc.call(
            "diff_stats",
            json!({ "id": id, "target": { "kind": "compare", "from": main, "to": feature } })
        )
        .unwrap(),
        json!([{ "path": "a.txt", "added": 1, "removed": 1, "binary": false, "eolOnly": false }])
    );

    let d = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "compare", "from": main, "to": feature }, "path": "a.txt" }),
        )
        .unwrap();
    assert_eq!(d["hunks"][0]["lines"][1]["text"], "feature");

    let wc = ipc
        .call(
            "compare",
            json!({ "id": id, "a": feature, "b": { "kind": "worktree" }, "mode": "snapshot" }),
        )
        .unwrap();
    assert_eq!(wc["files"][0]["path"], "a.txt");

    ipc.call(
        "take_version",
        json!({ "id": id, "rev": "Feature", "path": "a.txt" }),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "feature\n"
    );
}

#[test]
fn the_shown_repo_tells_its_overlap_and_again_when_the_main_check_is_toggled() {
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::Listener;

    let ipc = Ipc::new();
    let (tx, rx) = mpsc::channel();
    ipc.app.listen_any(REPO_NEWS, move |event| {
        let news: serde_json::Value = serde_json::from_str(event.payload()).unwrap();
        if news["kind"] == "overlap" {
            let _ = tx.send(news);
        }
    });
    let (repo_tx, repo_rx) = mpsc::channel();
    ipc.app.listen_any(REPO_CHANGED, move |event| {
        let _ = repo_tx.send(event.payload().to_owned());
    });
    let told = || rx.recv_timeout(Duration::from_secs(10)).expect("overlap");
    let bare = tempfile::tempdir().unwrap();
    let url = bare.path().join("o.git");
    let url = url.to_str().unwrap();
    let mine = TestRepo::init();
    mine.write("a.txt", "a\n").commit_all("a");
    mine.git(&["init", "-q", "--bare", "-b", "main", url]);
    mine.git(&["remote", "add", "origin", url]);
    mine.git(&["push", "-q", "-u", "origin", "main"]);

    let theirs = TestRepo::init();
    theirs.git(&["config", "user.name", "JG"]);
    theirs.git(&["remote", "add", "origin", url]);
    theirs.git(&["pull", "-q", "origin", "main"]);
    theirs.write("a.txt", "theirs\n").commit_all("JG - a");
    theirs.git(&["push", "-q", "origin", "HEAD:main"]);
    mine.git(&["fetch", "-q"]);
    mine.write("a.txt", "mine\n");

    let id = open(&ipc, &mine)["id"].clone();
    ipc.call(
        "set_repo_shown",
        json!({ "id": id, "shown": true, "lfsPrefetch": false }),
    )
    .unwrap();
    let got = told();
    assert_eq!(got["id"], id);
    assert_eq!(got["fresh"], json!([]), "it merges, so no heads-up");
    assert_eq!(got["overlap"]["against"], json!(["origin/main"]));
    let file = &got["overlap"]["files"][0];
    assert_eq!(file["path"], "a.txt");
    assert_eq!(file["risk"], "mayConflict");
    assert_eq!(file["authors"], json!(["JG"]));
    assert_eq!(file["dirty"], true);
    assert!(file["newestCommit"].as_str().unwrap().len() == 40);

    let args = json!({ "id": id });
    assert_eq!(ipc.call("overlap_main_check", args.clone()).unwrap(), true);
    while repo_rx.try_recv().is_ok() {}
    assert_eq!(
        ipc.call("overlap_main_check", json!({ "id": id, "set": false }))
            .unwrap(),
        false
    );
    assert_eq!(ipc.call("overlap_main_check", args.clone()).unwrap(), false);
    told();
    assert!(
        repo_rx.try_recv().is_err(),
        "overlap toggle must not emit repo-changed"
    );
    ipc.call("set_repo_shown", json!({ "id": id, "shown": false }))
        .unwrap();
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
fn proposals_review_approve_request_changes_and_reject_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("hello.txt", "v1\n").commit_all("initial");
    repo.write("hello.txt", "v2\n");

    let opened = repo::open(repo.path()).unwrap();
    let git = gitgud_core::cli::GitCli::new(&git::locate().unwrap());
    let p1 = gitgud_core::proposals::create_proposal(
        &opened,
        &git,
        &gitgud_core::proposals::CreateProposalInput {
            message: "feat: agent proposal 1".into(),
            why: Some("improves greeting".into()),
            agent: Some("claude".into()),
            paths: vec!["hello.txt".into()],
            hunk_ids: vec![],
        },
    )
    .unwrap();

    let id = open(&ipc, &repo)["id"].clone();

    let listed = ipc
        .call(
            "repo_status_extras",
            json!({ "id": id, "includeStats": false }),
        )
        .unwrap()["proposals"]["proposals"]
        .take();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], p1.id);

    let pdiff = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "proposal", "proposalId": p1.id }, "path": "hello.txt" }),
        )
        .unwrap();
    assert!(!pdiff["hunks"].as_array().unwrap().is_empty());

    let updated = ipc
        .call(
            "proposal_request_changes",
            json!({ "id": id, "proposalId": p1.id, "comment": "add docstring" }),
        )
        .unwrap();
    assert_eq!(updated["status"], "changesRequested");

    ipc.call(
        "proposal_op",
        json!({
            "id": id,
            "op": {
                "kind": "approve",
                "proposalId": p1.id,
                "message": "feat: approved greeting",
                "selectedPaths": ["hello.txt"]
            }
        }),
    )
    .unwrap();
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]).trim(),
        "feat: approved greeting"
    );

    repo.write("extra.txt", "discard me\n");
    let p2 = gitgud_core::proposals::create_proposal(
        &opened,
        &git,
        &gitgud_core::proposals::CreateProposalInput {
            message: "feat: rejectable".into(),
            why: None,
            agent: Some("codex".into()),
            paths: vec!["extra.txt".into()],
            hunk_ids: vec![],
        },
    )
    .unwrap();
    repo.write("other.txt", "discard me too\n");
    let p3 = gitgud_core::proposals::create_proposal(
        &opened,
        &git,
        &gitgud_core::proposals::CreateProposalInput {
            message: "feat: also rejectable".into(),
            why: None,
            agent: Some("codex".into()),
            paths: vec!["other.txt".into()],
            hunk_ids: vec![],
        },
    )
    .unwrap();
    ipc.call(
        "proposal_op",
        json!({ "id": id, "op": { "kind": "reject", "proposalIds": [p2.id, p3.id], "reason": "not needed" } }),
    )
    .unwrap();
    let after = ipc
        .call(
            "repo_status_extras",
            json!({ "id": id, "includeStats": false }),
        )
        .unwrap()["proposals"]["proposals"]
        .take();
    for p in [&p2.id, &p3.id] {
        assert!(
            after
                .as_array()
                .unwrap()
                .iter()
                .any(|x| &x["id"] == p && x["status"] == "rejected")
        );
    }

    let damaged = repo
        .path()
        .join(format!(".git/gitgud/proposals/{}.json", p3.id));
    std::fs::write(&damaged, "{").unwrap();
    let inbox = ipc
        .call(
            "repo_status_extras",
            json!({ "id": id, "includeStats": false }),
        )
        .unwrap()["proposals"]
        .take();
    assert_eq!(inbox["unreadable"][0]["id"], p3.id);
    ipc.call(
        "proposal_op",
        json!({ "id": id, "op": { "kind": "remove", "proposalId": p3.id } }),
    )
    .unwrap();
    assert!(!damaged.exists());
}

#[test]
fn stacks_lfs_cache_ai_and_agent_setup_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("base.txt", "base\n").commit_all("base");
    repo.git(&["remote", "add", "origin", "https://github.com/Max/boat.git"]);
    repo.git(&["branch", "-M", "main"]);
    repo.git(&["checkout", "-b", "stack/part1"]);
    repo.write("p1.txt", "one\n").commit_all("part1");
    repo.git(&["checkout", "-b", "stack/part2"]);
    repo.write("p2.txt", "two\n").commit_all("part2");
    repo.git(&["checkout", "main"]);
    repo.write("up.txt", "up\n").commit_all("advance main");
    repo.git(&["checkout", "stack/part2"]);

    let id = open(&ipc, &repo)["id"].clone();

    let stacks = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["stacks"].take();
    let arr = stacks.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["levels"][0]["needsRestack"], true);
    assert_eq!(
        arr[0]["levels"][1]["prUrl"],
        "https://github.com/Max/boat/compare/stack/part1...stack/part2?expand=1"
    );

    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "restack", "topBranch": "stack/part2", "onto": "main" } }),
    )
    .unwrap();
    let after_restack = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["stacks"].take();
    assert_eq!(after_restack[0]["levels"][0]["needsRestack"], false);

    let lfs_stats = ipc
        .call("lfs_cache", json!({ "id": id, "prune": false }))
        .unwrap();
    assert_eq!(lfs_stats["objectCount"], 0);

    let ai = ipc.call("ai_providers", json!({})).unwrap();
    assert!(ai["cliAvailable"].is_array());

    let written = ipc
        .call("agent_setup", json!({ "id": id, "target": "generic" }))
        .unwrap();
    assert_eq!(written, "GITGUD_AGENT.md");
    assert!(repo.path().join("GITGUD_AGENT.md").is_file());

    let claude = ipc
        .call(
            "agent_setup",
            json!({ "id": id, "target": "claude", "withHooks": true }),
        )
        .unwrap();
    assert_eq!(
        claude,
        ".claude/skills/gitgud/SKILL.md + .claude/settings.local.json"
    );
    assert!(repo.path().join(".claude/skills/gitgud/SKILL.md").is_file());
    assert!(repo.path().join(".claude/settings.local.json").is_file());
}

#[test]
fn stale_origin_timings_refresh_index_and_worktree_proposal_through_ipc() {
    let ipc = Ipc::new();
    let main = TestRepo::init();
    main.write("app.txt", "v1\n").commit_all("initial");
    let wt_parent = tempfile::tempdir().unwrap();
    let wt_dir = wt_parent.path().join("agent-wt");
    main.git(&[
        "worktree",
        "add",
        "-b",
        "agent/wt",
        wt_dir.to_str().unwrap(),
    ]);
    std::fs::write(wt_dir.join("app.txt"), "v2\n").unwrap();

    let id = open(&ipc, &main)["id"].clone();
    ipc.call("repo_state", json!({ "id": id })).unwrap();
    ipc.call("refresh_index", json!({ "id": id })).unwrap();

    let timings = ipc.call("recent_timings", json!({})).unwrap();
    assert!(!timings.as_array().unwrap().is_empty());

    let stale = ipc
        .call(
            "stale_origin_commits",
            json!({ "id": id, "upstream": "origin/main" }),
        )
        .unwrap();
    assert_eq!(stale.as_array().unwrap().len(), 0);

    let wts = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["worktrees"].take();
    assert!(
        wts.as_array()
            .unwrap()
            .iter()
            .any(|w| w["isMain"] == false && w["dirtyCount"] == 1)
    );

    let prop = ipc
        .call(
            "propose_from_worktree",
            json!({
                "id": id,
                "worktreePath": wt_dir,
                "message": "feat: wt ipc",
                "why": "ipc test",
                "agent": "codex"
            }),
        )
        .unwrap();
    assert_eq!(prop["status"], "pending");
    main.git(&["worktree", "remove", "--force", wt_dir.to_str().unwrap()]);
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
fn app_stats_runs_off_worker_and_recovers_from_poisoned_monitor() {
    let ipc = Ipc::new();
    let monitor = ipc.app.state::<commands::tools::Monitor>();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = monitor.0.lock().unwrap();
        panic!("intentional monitor poison");
    }));

    let stats = ipc.call("app_stats", json!({})).unwrap();
    assert!(stats["appBytes"].as_u64().unwrap() > 0, "{stats}");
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

#[test]
fn jobs_through_ipc_list_detail_emit_and_dismiss() {
    use std::sync::{Arc, Mutex};
    use tauri::Listener;

    let ipc = Ipc::new();
    let local = history();
    let origin = tempfile::tempdir().unwrap();
    let bare = origin.path().join("o.git");
    local.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    local.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    let events = Arc::new(Mutex::new(Vec::<Value>::new()));
    let sink = events.clone();
    ipc.app.listen_any(JOB, move |e| {
        sink.lock()
            .unwrap()
            .push(serde_json::from_str(e.payload()).unwrap());
    });
    let id = open(&ipc, &local)["id"].clone();
    ipc.call("fetch", json!({ "id": id })).unwrap();

    let jobs = ipc.call("jobs_list", json!({})).unwrap();
    let fetch = jobs
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["kind"] == "fetch")
        .expect("a fetch job")
        .clone();
    assert_eq!(fetch["state"], "done");
    assert_eq!(fetch["repo"], id);
    assert_eq!(fetch["steps"][0]["name"], "Fetch");
    let states: Vec<_> = events
        .lock()
        .unwrap()
        .iter()
        .filter(|j| j["id"] == fetch["id"])
        .map(|j| j["state"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(states.first().map(String::as_str), Some("queued"));
    assert_eq!(states.last().map(String::as_str), Some("done"));

    let detail = ipc
        .call("job_detail", json!({ "id": fetch["id"] }))
        .unwrap();
    assert!(
        detail["log"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["kind"] == "command" && l["text"].as_str().unwrap().contains("fetch")),
        "{detail}"
    );
    assert_eq!(
        ipc.call("cancel_job", json!({ "id": fetch["id"] }))
            .unwrap(),
        false
    );

    ipc.call("jobs_dismiss", json!({ "ids": [fetch["id"]] }))
        .unwrap();
    assert_eq!(
        ipc.call("job_detail", json!({ "id": fetch["id"] }))
            .unwrap(),
        Value::Null
    );
    ipc.call("jobs_dismiss", json!({})).unwrap();
    assert!(
        ipc.call("jobs_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .all(|j| j["state"] == "running" || j["state"] == "queued")
    );
}
