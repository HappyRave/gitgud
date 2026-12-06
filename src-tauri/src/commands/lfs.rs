use gitgud_core::lfs::{LfsCacheStats, LfsInfo, LfsLock};
use gitgud_core::library::LibraryStore;
use gitgud_core::partial_lfs::{FollowCheck, Followed, LfsPlan, PartialState};
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use tauri::{AppHandle, Manager, Runtime};

#[tauri::command]
pub async fn lfs_locks<R: Runtime>(app: AppHandle<R>, id: u32) -> Result<Vec<LfsLock>, Error> {
    crate::blocking(app, move |app| {
        app.state::<Session>()
            .lfs_locks_and_record(id, &app.state::<LibraryStore>())
    })
    .await
}

#[tauri::command]
pub async fn lfs_partial_apply<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    state: Option<PartialState>,
) -> Result<LfsPlan, Error> {
    crate::blocking(app, move |app| {
        app.state::<Session>()
            .lfs_partial_apply(id, state, |progress| {
                crate::emit_task_progress(app, id, "lfs", progress);
            })
    })
    .await
}

#[tauri::command]
pub async fn lfs_partial_update<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    state: Option<PartialState>,
    limit: Option<u64>,
) -> Result<Followed, Error> {
    crate::blocking(app, move |app| {
        app.state::<Session>()
            .lfs_partial_update(id, state, limit, |progress| {
                crate::emit_task_progress(app, id, "lfs", progress);
            })
    })
    .await
}

#[tauri::command]
pub async fn lfs_fetch_object<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    oid: String,
    size: u64,
    path: Option<String>,
) -> Result<bool, Error> {
    crate::blocking(app, move |app| {
        app.state::<Session>().lfs_fetch_object_with_progress(
            id,
            &oid,
            size,
            path.as_deref(),
            |progress| {
                crate::emit_task_progress(app, id, "lfs", progress);
            },
        )
    })
    .await
}

session_cmd!(lfs_info(id: u32) -> LfsInfo => |s| s.lfs_info(id));
session_cmd!(lfs_lock(id: u32, path: String) -> () => |s| s.lfs_lock(id, &path));
session_cmd!(lfs_unlock(id: u32, path: String, force: Option<bool>) -> () => |s| {
    s.lfs_unlock(id, &path, force.unwrap_or(false))
});
session_cmd!(lfs_locks_in_push(id: u32, remote: String, remote_branch: String, branch: String) -> Vec<LfsLock> => |s| {
    s.lfs_locks_in_push(id, &remote, &remote_branch, &branch)
});
session_cmd!(lfs_cache_stats(id: u32) -> LfsCacheStats => |s| s.lfs_cache_stats(id));
session_cmd!(lfs_prune(id: u32) -> LfsCacheStats => |s| s.lfs_prune(id));
session_cmd!(lfs_partial_plan(id: u32, state: Option<PartialState>) -> LfsPlan => |s| s.lfs_partial_plan(id, state));
session_cmd!(lfs_partial_save_seen(id: u32, seen: Vec<String>) -> () => |s| s.lfs_partial_save_seen(id, &seen));
session_cmd!(lfs_follow_check(id: u32) -> FollowCheck => |s| s.lfs_follow_check(id));
session_cmd!(prefetch_upstream_lfs(id: u32) -> bool => |s| s.prefetch_upstream_lfs(id));
