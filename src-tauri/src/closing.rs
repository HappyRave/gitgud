use std::sync::atomic::{AtomicBool, Ordering};

use gitgud_core::session::Session;
use tauri::{Manager, Runtime, Window, WindowEvent};

/// Set once a close waits for a write.
#[derive(Default)]
pub(crate) struct CloseWaits(AtomicBool);

/// Holds a close back until the write under way ends, so git isn't cut off halfway. Asked a
/// second time, the window closes at once: a commit hook can hang.
pub(crate) fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if !window.state::<Session>().writing()
        || window.state::<CloseWaits>().0.swap(true, Ordering::Relaxed)
    {
        return;
    }
    api.prevent_close();
    let window = window.clone();
    std::thread::spawn(move || {
        window.state::<Session>().wait_for_writes();
        if let Err(e) = window.close() {
            eprintln!("gitgud: cannot close the window: {e}");
        }
    });
}
