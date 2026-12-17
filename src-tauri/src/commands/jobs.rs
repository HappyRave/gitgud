use std::sync::Mutex;

use gitgud_core::jobs::{Job, JobDetail, JobId, Taskbar};
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Manager, Runtime, State};

/// Sends every job change to the webview as [`crate::JOB`] (and the ended jobs that dropped
/// out as [`crate::JOBS_DROPPED`]), and keeps the taskbar button's progress in step.
pub(crate) fn forward<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    let shown = Mutex::new(Taskbar::Idle);
    app.state::<Session>()
        .jobs()
        .set_listener(move |job: &Job, dropped: &[JobId]| {
            crate::emit(&handle, crate::JOB, job.clone());
            if !dropped.is_empty() {
                crate::emit(&handle, crate::JOBS_DROPPED, dropped.to_vec());
            }
            let now = handle.state::<Session>().jobs().taskbar();
            let mut shown = shown.lock().unwrap_or_else(|e| e.into_inner());
            if *shown != now {
                *shown = now;
                show_taskbar(&handle, now);
            }
        });
}

fn show_taskbar<R: Runtime>(app: &AppHandle<R>, taskbar: Taskbar) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let (status, progress) = match taskbar {
        Taskbar::Idle => (ProgressBarStatus::None, None),
        Taskbar::Busy => (ProgressBarStatus::Indeterminate, None),
        Taskbar::Percent(p) => (ProgressBarStatus::Normal, Some(u64::from(p))),
    };
    if let Err(e) = window.set_progress_bar(ProgressBarState {
        status: Some(status),
        progress,
    }) {
        eprintln!("gitgud: cannot show taskbar progress: {e}");
    }
}

#[tauri::command]
pub async fn jobs_list(session: State<'_, Session>) -> Result<Vec<Job>, Error> {
    Ok(session.jobs().list())
}

#[tauri::command]
pub async fn job_detail<R: Runtime>(
    app: AppHandle<R>,
    id: JobId,
) -> Result<Option<JobDetail>, Error> {
    crate::blocking(app, move |app| Ok(app.state::<Session>().jobs().detail(id))).await
}

#[tauri::command]
pub async fn cancel_job(session: State<'_, Session>, id: JobId) -> Result<bool, Error> {
    Ok(session.jobs().cancel(id))
}

/// Forgets ended jobs `ids`, or every ended job when `ids` is missing.
#[tauri::command]
pub async fn jobs_dismiss(
    session: State<'_, Session>,
    ids: Option<Vec<JobId>>,
) -> Result<(), Error> {
    match ids {
        Some(ids) => session.jobs().dismiss(&ids),
        None => session.jobs().clear_ended(),
    }
    Ok(())
}
