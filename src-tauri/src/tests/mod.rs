pub(super) use super::*;
pub(super) use gitgud_core::launch::validate_external_url;
pub(super) use gitgud_core::testing::TestRepo;
pub(super) use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::{InvokeRequest, WebviewWindow};

mod git;
mod library;
mod media;
mod merge;
mod repo;
mod tools;
mod unity_lfs;

/// Invokes `cmd` through the real IPC path, with JSON args as the webview sends them.
pub(super) struct Ipc {
    pub(super) library_dir: tempfile::TempDir,
    pub(super) app: tauri::App<MockRuntime>,
    webview: WebviewWindow<MockRuntime>,
}

impl Ipc {
    pub(super) fn new() -> Self {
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

    pub(super) fn call(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: (if cfg!(windows) {
                "http://tauri.localhost"
            } else {
                "tauri://localhost"
            })
            .parse()
            .unwrap(),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        };
        get_ipc_response(&self.webview, request).map(|body| body.deserialize().unwrap())
    }
}

pub(super) fn history() -> TestRepo {
    let repo = TestRepo::init();
    repo.write("a.txt", "a").commit_all("first");
    repo.write("a.txt", "b").commit_all("second");
    repo.git(&["tag", "v1"]);
    repo
}

/// Opens `repo` and reads its files as the page does, then waits for the index stat refresh
/// that may start.
pub(super) fn open(ipc: &Ipc, repo: &TestRepo) -> Value {
    let opening = ipc
        .call("open_repo", json!({ "path": repo.path() }))
        .unwrap();
    let opened = ipc
        .call("refresh_repo", json!({ "id": opening["id"] }))
        .unwrap();
    wait_for_stat_refresh(ipc);
    opened
}

/// Waits for the index stat refresh a status read may start, whose `index.lock`
/// would fail the test's next git command.
pub(super) fn wait_for_stat_refresh(ipc: &Ipc) {
    let session = ipc.app.state::<Session>();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while session.refreshing_index_stats() {
        assert!(
            std::time::Instant::now() < deadline,
            "the stat refresh never ended"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// The repo id a `repo-changed` payload names, as `Value::to_string` writes it.
pub(super) fn changed_id(payload: &str) -> String {
    serde_json::from_str::<Value>(payload).unwrap()["id"].to_string()
}
