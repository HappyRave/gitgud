use gitgud_core::lfs::{LfsCacheStats, LfsLock};
use gitgud_core::partial_lfs::{Followed, LfsPlan, PartialState};
use tauri::{AppHandle, Runtime};

use crate::JobError;

#[tauri::command]
pub async fn lfs_partial_apply<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    state: Option<PartialState>,
) -> Result<LfsPlan, JobError> {
    crate::with_job_error(app, move |s| s.lfs_partial_apply(id, state, |_| {})).await
}

#[tauri::command]
pub async fn lfs_partial_update<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    state: Option<PartialState>,
    limit: Option<u64>,
) -> Result<Followed, JobError> {
    crate::with_job_error(app, move |s| s.lfs_partial_update(id, state, limit, |_| {})).await
}

#[tauri::command]
pub async fn lfs_follow_scene<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    scene: String,
) -> Result<Followed, JobError> {
    crate::with_job_error(app, move |s| s.lfs_follow_scene(id, &scene, |_| {})).await
}

#[tauri::command]
pub async fn lfs_fetch_object<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    oid: String,
    size: u64,
    path: Option<String>,
) -> Result<bool, JobError> {
    crate::with_job_error(app, move |s| {
        s.lfs_fetch_object_with_progress(id, &oid, size, path.as_deref(), |_| {})
    })
    .await
}

session_cmd!(lfs_set_lock(id: u32, path: String, locked: bool, force: Option<bool>) -> () => |s| {
    if locked {
        s.lfs_lock(id, &path)
    } else {
        s.lfs_unlock(id, &path, force.unwrap_or(false))
    }
});
session_cmd!(lfs_locks_in_push(id: u32, remote: String, remote_branch: String, branch: String) -> Vec<LfsLock> => |s| {
    s.lfs_locks_in_push(id, &remote, &remote_branch, &branch)
});
session_cmd!(lfs_cache(id: u32, prune: bool) -> LfsCacheStats => |s| {
    if prune {
        s.lfs_prune(id)
    } else {
        s.lfs_cache_stats(id)
    }
});
session_cmd!(lfs_partial_plan(id: u32, state: Option<PartialState>) -> LfsPlan => |s| s.lfs_partial_plan(id, state));
session_cmd!(lfs_partial_save_seen(id: u32, seen: Vec<String>) -> () => |s| s.lfs_partial_save_seen(id, &seen));
