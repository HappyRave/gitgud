use gitgud_core::jobs::{self, JobId};
use gitgud_core::library::LibraryStore;
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use gitgud_core::task::Progress;
use tauri::{AppHandle, Builder, Emitter, Manager, Runtime};

mod commands;
mod images;
mod updater;

/// Runs `f` on tauri's blocking pool. Network and other long git work goes here,
/// so it never holds one of the few async workers every other command waits on;
/// a panic in `f` comes back as an error instead of a request that never answers.
pub(crate) async fn blocking<R: Runtime, T: Send + 'static>(
    app: AppHandle<R>,
    f: impl FnOnce(&AppHandle<R>) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tauri::async_runtime::spawn_blocking(move || f(&app))
        .await
        .map_err(|e| Error::Read(format!("a background task failed: {e}")))?
}

/// Emitted with [`RepoChanged`] when files or refs change outside gitgud.
pub(crate) const REPO_CHANGED: &str = "repo-changed";

/// A repo changed outside gitgud; `changes` is its changed-file count when it was read,
/// so a hidden tab keeps its count without refreshing.
#[derive(Clone, serde::Serialize)]
pub(crate) struct RepoChanged {
    pub id: u32,
    pub changes: Option<usize>,
}

pub(crate) fn emit_repo_changed<R: Runtime>(app: &AppHandle<R>, id: u32, changes: Option<usize>) {
    emit(app, REPO_CHANGED, RepoChanged { id, changes });
}
/// Emitted with what the shown repo's background work found (`gitgud_core::session::News` and its `id`).
pub(crate) const REPO_NEWS: &str = "repo-news";
/// Emitted while fetch, pull, push, tag, or partial-LFS runs: `{ id, op, progress }`.
pub(crate) const TASK_PROGRESS: &str = "task-progress";
pub(crate) const CLONE_PROGRESS: &str = "clone-progress";
/// Emitted with the job each time one is added or changes (`gitgud_core::jobs::Job`).
pub(crate) const JOB: &str = "job";
pub(crate) const JOBS_DROPPED: &str = "jobs-dropped";
pub(crate) const FETCH_MANY_PROGRESS: &str = "fetch-many-progress";

#[derive(Clone, serde::Serialize)]
struct TaskProgress {
    id: u32,
    op: &'static str,
    progress: Progress,
}

pub(crate) fn emit<R: Runtime, T: serde::Serialize + Clone>(
    app: &AppHandle<R>,
    event: &str,
    payload: T,
) {
    if let Err(e) = app.emit(event, payload) {
        eprintln!("gitgud: cannot emit {event}: {e}");
    }
}

/// An error with the job it failed in, so the UI can open that job's log.
#[derive(Debug, serde::Serialize)]
pub(crate) struct JobError {
    #[serde(flatten)]
    error: Error,
    job: Option<JobId>,
}

/// As [`blocking`], for a long git run on repo `id`: its progress goes out as
/// [`TASK_PROGRESS`] for `op`, and a failure names its job.
pub(crate) async fn with_progress<R: Runtime, T: Send + 'static>(
    app: AppHandle<R>,
    id: u32,
    op: &'static str,
    f: impl FnOnce(&Session, &mut dyn FnMut(Progress)) -> Result<T, Error> + Send + 'static,
) -> Result<T, JobError> {
    tauri::async_runtime::spawn_blocking(move || {
        jobs::take_failed();
        let mut progress = |progress| emit(&app, TASK_PROGRESS, TaskProgress { id, op, progress });
        f(&app.state::<Session>(), &mut progress).map_err(|error| JobError {
            error,
            job: jobs::take_failed(),
        })
    })
    .await
    .map_err(|e| JobError {
        error: Error::Read(format!("a background task failed: {e}")),
        job: None,
    })?
}

fn app_with_library<R: Runtime>(builder: Builder<R>, library: Option<LibraryStore>) -> Builder<R> {
    let builder = if let Some(store) = library {
        builder.manage(store)
    } else {
        builder
    };
    builder
        .manage(Session::default())
        .manage(commands::library::ActiveClone::default())
        .manage(commands::library::ActiveFetchMany::default())
        .manage(commands::library::TabsDue::default())
        .manage(commands::tools::Monitor::default())
        .manage(commands::tools::ToolsCache::default())
        .manage(updater::PendingUpdate::default())
        .register_asynchronous_uri_scheme_protocol("gitgud", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let uri = request.uri().to_string();
            let method = request.method().to_string();
            let range = request
                .headers()
                .get(tauri::http::header::RANGE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let body = request.into_body();
            let arrived = std::time::Instant::now();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(images::respond_timed(
                    &app.state::<Session>(),
                    &method,
                    &uri,
                    range.as_deref(),
                    &body,
                    arrived,
                ));
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::git::git_info,
            commands::tools::launch_path,
            commands::tools::set_text_size,
            commands::repo::open_repo,
            commands::repo::close_repo,
            commands::repo::repo_state,
            commands::repo::graph_rows,
            commands::repo::graph_find,
            commands::repo::graph_find_files,
            commands::repo::graph_row_of,
            commands::repo::commit_detail,
            commands::repo::commit_file_diff,
            commands::repo::worktree_file_diff,
            commands::repo::stage_hunk,
            commands::repo::unstage_hunk,
            commands::repo::discard,
            commands::repo::discard_hunk,
            commands::repo::refresh_repo,
            commands::keeper::show_repo,
            commands::keeper::hide_repo,
            commands::keeper::refresh_locks,
            commands::repo::set_graph_order,
            commands::repo::stage,
            commands::repo::unstage,
            commands::repo::commit,
            commands::repo::head_commit_message,
            commands::repo::reset,
            commands::repo::undo,
            commands::repo::redo,
            commands::git::fetch,
            commands::git::cancel_task,
            commands::jobs::jobs_list,
            commands::jobs::job_detail,
            commands::jobs::cancel_job,
            commands::jobs::jobs_dismiss,
            commands::git::pull,
            commands::git::push_info,
            commands::git::push,
            commands::git::delete_remote_branch,
            commands::repo::op_log,
            commands::repo::restore_to,
            commands::repo::restore_files,
            commands::git::branches,
            commands::git::branch_times,
            commands::git::checkout,
            commands::git::create_branch,
            commands::git::rename_branch,
            commands::git::delete_branch,
            commands::git::set_upstream,
            commands::git::checkout_remote,
            commands::git::checkout_options,
            commands::git::checkout_option,
            commands::git::stash_and_checkout,
            commands::merge::predict_merge,
            commands::merge::merge,
            commands::merge::conflict_text,
            commands::merge::conflict_sides,
            commands::merge::resolve_with,
            commands::merge::resolve_side,
            commands::merge::merge_abort,
            commands::merge::merge_commit,
            commands::merge::predict_rebase,
            commands::merge::rebase,
            commands::merge::rebase_step,
            commands::merge::predict_cherry_pick,
            commands::merge::predict_revert,
            commands::merge::cherry_pick,
            commands::merge::revert_commit,
            commands::merge::sequencer_step,
            commands::git::stashes,
            commands::git::stash_detail,
            commands::git::stash_file_diff,
            commands::git::stash_save,
            commands::git::stash_files,
            commands::git::ignore_path,
            commands::git::stash_apply,
            commands::git::stash_pop,
            commands::git::stash_drop,
            commands::git::pr_url,
            commands::tools::open_external_url,
            commands::merge::history_plan,
            commands::merge::plan_preview,
            commands::merge::preview_rows,
            commands::merge::plan_preview_end,
            commands::merge::predicted_file,
            commands::merge::run_plan,
            commands::merge::reword_tip,
            commands::merge::quick_edit,
            commands::library::library_load,
            commands::library::library_reveal,
            commands::library::library_find_repos,
            commands::library::library_summaries,
            commands::library::library_add_repos,
            commands::library::library_remove_repo,
            commands::library::library_locate_repo,
            commands::library::library_move_repo,
            commands::library::library_pin_repo,
            commands::library::library_create_folder,
            commands::library::library_rename_folder,
            commands::library::library_delete_folder,
            commands::library::library_move_folder,
            commands::library::library_save_tabs,
            commands::library::library_undo,
            commands::library::library_redo,
            commands::library::scan_folder,
            commands::library::library_rescan_folder,
            commands::library::library_apply_scan,
            commands::library::clone_repo,
            commands::library::cancel_clone,
            commands::library::fetch_many,
            commands::repo::stage_lines,
            commands::repo::unstage_lines,
            commands::repo::discard_lines,
            commands::git::config_get_identity,
            commands::git::config_set_identity,
            commands::git::git_inventory,
            commands::git::git_set_choice,
            commands::git::git_latest,
            commands::git::remote_repos,
            commands::git::git_update_system,
            commands::git::git_install_system,
            commands::git::git_config_compare,
            commands::git::git_check_remote,
            commands::git::remote_list,
            commands::git::remote_set_url,
            commands::git::remote_add,
            commands::git::remote_rename,
            commands::git::remote_remove,
            commands::ssh::ssh_overview,
            commands::ssh::ssh_test,
            commands::ssh::ssh_scan_host,
            commands::ssh::ssh_trust_host,
            commands::ssh::ssh_use_key,
            commands::ssh::ssh_generate,
            commands::unity::unity_info,
            commands::unity::unity_meta_issues,
            commands::unity::unity_setup_and_remerge,
            commands::unity::unity_remerge_conflicts,
            commands::unity::unity_confirm_verify,
            commands::unity::unity_check_open_assets,
            commands::lfs::lfs_info,
            commands::lfs::lfs_lock,
            commands::lfs::lfs_unlock,
            commands::lfs::lfs_locks_in_push,
            commands::git::tags,
            commands::git::create_tag,
            commands::git::delete_tag,
            commands::git::push_tag,
            commands::git::delete_remote_tag,
            commands::repo::file_history,
            commands::repo::blame_file,
            commands::repo::op_log_stats,
            commands::repo::op_log_prune,
            commands::repo::outside_reflog,
            commands::repo::has_commit_graph,
            commands::repo::write_commit_graph,
            commands::tools::cache_stats,
            commands::tools::clear_unity_caches,
            commands::tools::clear_preview_cache,
            commands::tools::app_stats,
            commands::tools::repo_caches,
            commands::tools::clear_repo_caches,
            commands::tools::repo_config_health,
            commands::tools::clean_repo_config,
            commands::tools::optimize_repo_git_config,
            commands::media::warm_textures,
            commands::unity::worktree_unity_diff,
            commands::unity::commit_unity_diff,
            commands::media::model_info,
            commands::unity::file_stamp,
            commands::unity::unity_asset_info,
            commands::media::open_version,
            commands::media::font_info,
            commands::media::material_view,
            commands::media::material_users,
            commands::media::audio_info,
            commands::media::data_tables,
            commands::media::video_info,
            commands::media::sprite_sheet,
            commands::media::clip_curves,
            commands::media::clip_users,
            commands::unity::property_merge_offer,
            commands::unity::property_merge,
            commands::unity::property_merge_check,
            commands::unity::property_merge_draft,
            commands::unity::resolve_property_merge,
            commands::unity::unity_post_merge_check,
            commands::unity::unity_repo_setup_status,
            commands::unity::unity_apply_repo_setup,
            commands::repo::proposals_list,
            commands::repo::proposal_file_diff,
            commands::repo::proposal_approve,
            commands::repo::proposal_request_changes,
            commands::repo::proposal_reject,
            commands::repo::proposal_remove,
            commands::git::branch_stacks,
            commands::git::restack,
            commands::lfs::lfs_cache_stats,
            commands::lfs::lfs_prune,
            commands::lfs::lfs_partial_plan,
            commands::repo::change_stats,
            commands::repo::commit_stats,
            commands::repo::stash_stats,
            commands::repo::overlap_main_check,
            commands::repo::set_overlap_main_check,
            commands::tools::notify,
            commands::tools::launch_tools,
            commands::tools::reveal_path,
            commands::tools::open_terminal,
            commands::tools::open_in_editor,
            commands::repo::compare,
            commands::repo::compare_stats,
            commands::repo::compare_file_diff,
            commands::unity::compare_unity_diff,
            commands::repo::take_version,
            commands::lfs::lfs_partial_apply,
            commands::lfs::lfs_partial_update,
            commands::lfs::lfs_follow_scene,
            commands::lfs::lfs_partial_save_seen,
            commands::lfs::lfs_fetch_object,
            commands::tools::ai_providers,
            commands::tools::ai_draft_commit_message,
            commands::tools::agent_setup,
            commands::repo::stale_origin_commits,
            commands::repo::refresh_index,
            commands::tools::recent_timings,
            commands::repo::worktrees_list,
            commands::repo::propose_from_worktree,
            updater::update_check,
            updater::update_channels,
            updater::update_install
        ])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = Builder::default();
    // e2e runs (isolated by GITGUD_LIBRARY) keep the default window size.
    if std::env::var_os("GITGUD_LIBRARY").is_none() {
        // Decorations stay as tauri.conf.json sets them: the tab bar is the title bar.
        let flags = tauri_plugin_window_state::StateFlags::all()
            - tauri_plugin_window_state::StateFlags::DECORATIONS;
        builder = builder.plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(flags)
                .build(),
        );
    }
    app_with_library(builder, None)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let library_path = if let Some(custom) = std::env::var_os("GITGUD_LIBRARY") {
                std::path::PathBuf::from(custom)
            } else {
                app.path().app_data_dir()?.join("library.json")
            };
            if let Some(parent) = library_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let jobs_path = library_path.with_file_name("jobs.json");
            app.manage(LibraryStore::open(library_path));
            app.state::<Session>().jobs().keep_history(jobs_path);
            commands::jobs::forward(app.handle());
            std::thread::spawn(gitgud_core::preview::clean_stale_open_copies);

            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main")
                && let Err(e) = window.with_webview(|wv| unsafe {
                    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
                    use windows_core::Interface;
                    if let Ok(core) = wv.controller().CoreWebView2()
                        && let Ok(settings) = core.Settings()
                        && let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>()
                    {
                        let _ = settings3.SetAreBrowserAcceleratorKeysEnabled(false);
                    }
                })
            {
                eprintln!("gitgud: cannot disable browser accelerator keys: {e}");
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                commands::library::flush_library(app);
                gitgud_core::preview::clean_open_copies();
            }
        });
}

#[cfg(test)]
mod tests;
