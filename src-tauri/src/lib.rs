use gitgud_core::jobs::{self, JobId};
use gitgud_core::library::LibraryStore;
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use tauri::{AppHandle, Builder, Emitter, Manager, Runtime};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

mod closing;
mod commands;
mod protocol;
mod updater;
#[cfg(debug_assertions)]
mod webview_env;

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
/// Emitted with the job each time one is added or changes (`gitgud_core::jobs::Job`).
pub(crate) const JOB: &str = "job";
pub(crate) const JOBS_DROPPED: &str = "jobs-dropped";
pub(crate) const FETCH_MANY_PROGRESS: &str = "fetch-many-progress";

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
#[derive(Debug, serde::Serialize, specta::Type)]
pub(crate) struct JobError {
    #[serde(flatten)]
    pub(crate) error: Error,
    pub(crate) job: Option<JobId>,
}

/// As [`blocking`], for a long git run whose failure names the failing job.
pub(crate) async fn with_job_error<R: Runtime, T: Send + 'static>(
    app: AppHandle<R>,
    f: impl FnOnce(&Session) -> Result<T, Error> + Send + 'static,
) -> Result<T, JobError> {
    with_job_error_app(app, move |app| f(&app.state::<Session>())).await
}

/// As [`with_job_error`], passing the [`AppHandle`] for commands that touch multiple states.
pub(crate) async fn with_job_error_app<R: Runtime, T: Send + 'static>(
    app: AppHandle<R>,
    f: impl FnOnce(&AppHandle<R>) -> Result<T, Error> + Send + 'static,
) -> Result<T, JobError> {
    tauri::async_runtime::spawn_blocking(move || {
        jobs::take_failed();
        f(&app).map_err(|error| JobError {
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

fn specta_builder<R: Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .function_casing(tauri_specta::Casing::SnakeCase)
        .dangerously_cast_bigints_to_number()
        .typ::<gitgud_core::session::News>()
        .typ::<gitgud_core::session::FetchManyProgress>()
        .typ::<gitgud_core::ops::CommitOptions>()
        .commands(tauri_specta::collect_commands![
            commands::git::git_info::<R>,
            commands::tools::launch_path,
            commands::tools::set_text_size::<R>,
            commands::repo::open_repo::<R>,
            commands::repo::close_repo::<R>,
            commands::repo::repo_state::<R>,
            commands::repo::repo_refs_extras::<R>,
            commands::repo::repo_status_extras::<R>,
            commands::repo::graph_rows::<R>,
            commands::repo::graph_find::<R>,
            commands::repo::graph_row_of,
            commands::repo::commit_detail::<R>,
            commands::repo::file_diff::<R>,
            commands::repo::worktree_mutate::<R>,
            commands::repo::refresh_repo::<R>,
            commands::keeper::set_repo_shown::<R>,
            commands::keeper::refresh_locks,
            commands::repo::set_graph_order::<R>,
            commands::repo::commit::<R>,
            commands::repo::head_commit_message::<R>,
            commands::repo::staged_reversions::<R>,
            commands::repo::head_distance::<R>,
            commands::repo::reset::<R>,
            commands::repo::fast_forward::<R>,
            commands::repo::revert_op::<R>,
            commands::git::fetch::<R>,
            commands::git::cancel_task,
            commands::jobs::jobs_list,
            commands::jobs::job_detail::<R>,
            commands::jobs::cancel_job,
            commands::jobs::jobs_dismiss,
            commands::git::pull::<R>,
            commands::git::push_info::<R>,
            commands::git::push::<R>,
            commands::repo::op_log::<R>,
            commands::repo::restore_files::<R>,
            commands::git::branch_times::<R>,
            commands::git::branch_op::<R>,
            commands::git::checkout_options::<R>,
            commands::merge::predict_conflicts::<R>,
            commands::merge::repo_merge_op::<R>,
            commands::merge::conflict_text::<R>,
            commands::merge::conflict_sides::<R>,
            commands::merge::resolve_conflict::<R>,
            commands::merge::predict_rebase::<R>,
            commands::git::stash_detail::<R>,
            commands::git::stash_op::<R>,
            commands::git::ignore_path::<R>,
            commands::git::pr_url::<R>,
            commands::tools::open_external_url::<R>,
            commands::merge::history_plan::<R>,
            commands::merge::plan_preview::<R>,
            commands::merge::preview_rows::<R>,
            commands::merge::plan_preview_end::<R>,
            commands::merge::predicted_file::<R>,
            commands::merge::history_edit::<R>,
            commands::library::library_load::<R>,
            commands::library::library_reveal::<R>,
            commands::library::library_find_repos::<R>,
            commands::library::library_summaries::<R>,
            commands::library::library_mutate::<R>,
            commands::library::library_save_tabs::<R>,
            commands::library::library_scan::<R>,
            commands::library::clone_repo::<R>,
            commands::library::cancel_clone,
            commands::library::fetch_many::<R>,
            commands::git::config_get_identity::<R>,
            commands::git::config_set_identity::<R>,
            commands::git::git_inventory::<R>,
            commands::git::git_set_choice::<R>,
            commands::git::git_latest::<R>,
            commands::git::remote_repos::<R>,
            commands::git::git_update_system::<R>,
            commands::git::git_install_system::<R>,
            commands::git::git_config_compare::<R>,
            commands::git::git_check_remote::<R>,
            commands::git::remote_list::<R>,
            commands::git::remote_mutate::<R>,
            commands::ssh::ssh_overview::<R>,
            commands::ssh::ssh_test::<R>,
            commands::ssh::ssh_scan_host::<R>,
            commands::ssh::ssh_configure::<R>,
            commands::ssh::ssh_generate::<R>,
            commands::unity::unity_meta_issues::<R>,
            commands::unity::unity_setup_and_remerge::<R>,
            commands::unity::unity_remerge_conflicts::<R>,
            commands::unity::unity_confirm_verify::<R>,
            commands::unity::unity_check_open_assets::<R>,
            commands::lfs::lfs_set_lock::<R>,
            commands::lfs::lfs_locks_in_push::<R>,
            commands::git::tag_op::<R>,
            commands::git::remote_tag_op::<R>,
            commands::repo::file_history::<R>,
            commands::repo::blame_file::<R>,
            commands::repo::op_log_maintenance::<R>,
            commands::repo::outside_reflog::<R>,
            commands::repo::has_commit_graph::<R>,
            commands::repo::write_commit_graph::<R>,
            commands::tools::cache_stats::<R>,
            commands::tools::clear_cache::<R>,
            commands::tools::vitals::<R>,
            commands::tools::repo_composition::<R>,
            commands::tools::repo_disk_space::<R>,
            commands::tools::repo_caches::<R>,
            commands::tools::clear_repo_caches::<R>,
            commands::tools::repo_config_health::<R>,
            commands::tools::fix_repo_config::<R>,
            commands::media::warm_textures,
            commands::unity::unity_diff::<R>,
            commands::media::model_info::<R>,
            commands::unity::file_stamp::<R>,
            commands::unity::unity_asset_info::<R>,
            commands::media::open_version::<R>,
            commands::media::font_info::<R>,
            commands::media::material_view::<R>,
            commands::media::audio_info::<R>,
            commands::media::data_tables::<R>,
            commands::media::video_info::<R>,
            commands::media::sprite_sheet::<R>,
            commands::media::clip_curves::<R>,
            commands::media::asset_users::<R>,
            commands::unity::property_merge_offer::<R>,
            commands::unity::property_merge::<R>,
            commands::unity::property_merge_validate::<R>,
            commands::unity::unity_post_merge_check::<R>,
            commands::unity::unity_repo_setup::<R>,
            commands::repo::proposal_op::<R>,
            commands::repo::proposal_request_changes::<R>,
            commands::lfs::lfs_cache::<R>,
            commands::lfs::lfs_partial_plan::<R>,
            commands::repo::overlap_main_check::<R>,
            commands::tools::notify::<R>,
            commands::tools::launch_tools::<R>,
            commands::tools::launch_in_repo::<R>,
            commands::repo::compare::<R>,
            commands::repo::diff_stats::<R>,
            commands::repo::take_version::<R>,
            commands::lfs::lfs_partial_apply::<R>,
            commands::lfs::lfs_partial_update::<R>,
            commands::lfs::lfs_follow_scene::<R>,
            commands::lfs::lfs_partial_save_seen::<R>,
            commands::lfs::lfs_fetch_object::<R>,
            commands::tools::ai_providers::<R>,
            commands::tools::ai_draft_commit_message::<R>,
            commands::tools::agent_setup::<R>,
            commands::repo::stale_origin_commits::<R>,
            commands::repo::refresh_index::<R>,
            commands::tools::recent_timings,
            commands::repo::propose_from_worktree::<R>,
            updater::update_check::<R>,
            updater::update_channels::<R>,
            updater::update_install::<R>
        ])
}

fn app_with_library<R: Runtime>(builder: Builder<R>, library: Option<LibraryStore>) -> Builder<R> {
    let builder = if let Some(store) = library {
        builder.manage(store)
    } else {
        builder
    };
    let protocol_pool = std::sync::Arc::new(protocol::ProtocolPool::default());
    builder
        .manage(Session::default())
        .manage(closing::CloseWaits::default())
        .on_window_event(closing::on_window_event)
        .manage(commands::library::ActiveClone::default())
        .manage(commands::library::ActiveFetchMany::default())
        .manage(commands::library::TabsDue::default())
        .manage(gitgud_core::vitals::Vitals::default())
        .manage(commands::tools::ToolsCache::default())
        .manage(updater::PendingUpdate::default())
        .register_asynchronous_uri_scheme_protocol("gitgud", move |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let uri = request.uri().to_string();
            let method = request.method().to_string();
            let range = request
                .headers()
                .get(tauri::http::header::RANGE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let origin = request
                .headers()
                .get(tauri::http::header::ORIGIN)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let body = request.into_body();
            let arrived = std::time::Instant::now();
            let (route_uri, asker) = (uri.clone(), origin.clone());
            let responder = std::sync::Arc::new(std::sync::Mutex::new(Some(responder)));
            let worker_responder = responder.clone();
            if !protocol_pool.spawn_for(&route_uri, move || {
                if let Some(r) = gitgud_core::sync::lock(&worker_responder).take() {
                    r.respond(protocol::respond_timed(
                        &app.state::<Session>(),
                        &method,
                        &uri,
                        range.as_deref(),
                        origin.as_deref(),
                        &body,
                        arrived,
                    ));
                }
            }) && let Some(r) = gitgud_core::sync::lock(&responder).take()
            {
                r.respond(protocol::service_unavailable(asker.as_deref()));
            }
        })
        .invoke_handler(specta_builder::<R>().invoke_handler())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let context = tauri::generate_context!();
    #[cfg(debug_assertions)]
    let context = webview_env::apply(context);

    let mut builder = Builder::default();
    // A debug build may run beside the installed one, and tests bring their own library.
    if !cfg!(debug_assertions) && std::env::var_os("GITGUD_LIBRARY").is_none() {
        // First of the plugins: a second gitgud ends here, before it touches anything.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_window(app);
        }));
    }
    // e2e runs (isolated by GITGUD_LIBRARY) keep the default window size.
    if let Some(flags) = window_state_flags() {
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
            gitgud_core::traffic::traffic().keep(library_path.with_file_name("traffic.json"));
            app.manage(LibraryStore::open(library_path));
            app.state::<Session>().jobs().keep_history(jobs_path);
            commands::jobs::forward(app.handle());
            std::thread::spawn(gitgud_core::open_copies::clean_stale_open_copies);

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
        .build(context)
        .expect("error while running tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                before_exit(app);
            }
        });
}

/// Brings the window to the front, out of the taskbar if it was there.
fn show_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main")
        && let Err(e) = window.unminimize().and_then(|()| window.set_focus())
    {
        eprintln!("gitgud: cannot show the window: {e}");
    }
}

pub(crate) fn before_exit<R: Runtime>(app: &AppHandle<R>) {
    commands::library::flush_library(app);
    app.state::<Session>().jobs().flush();
    gitgud_core::traffic::traffic().save();
    gitgud_core::open_copies::clean_open_copies();
}

/// What the window-state plugin keeps; `None` when it isn't loaded (tests bring their own library).
fn window_state_flags() -> Option<StateFlags> {
    // Decorations stay as tauri.conf.json sets them: the tab bar is the title bar.
    std::env::var_os("GITGUD_LIBRARY")
        .is_none()
        .then(|| StateFlags::all() - StateFlags::DECORATIONS)
}

pub(crate) fn save_window_state<R: Runtime>(app: &AppHandle<R>) {
    if let Some(flags) = window_state_flags()
        && let Err(e) = app.save_window_state(flags)
    {
        eprintln!("gitgud: cannot save the window's place: {e}");
    }
}

#[cfg(test)]
mod bindings;
#[cfg(test)]
mod tests;
