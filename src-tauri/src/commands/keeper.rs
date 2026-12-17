use std::path::Path;

use gitgud_core::library::LibraryStore;
use gitgud_core::repo::Error;
use gitgud_core::session::{News, Session};
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime, State};

#[derive(Clone, Serialize)]
struct RepoNews<'a> {
    id: u32,
    #[serde(flatten)]
    news: &'a News,
}

/// Starts repo `id`'s keeper on its own thread: what it tells goes to the webview as
/// [`crate::REPO_NEWS`]. It ends when the repo is closed.
pub(crate) fn start<R: Runtime>(app: &AppHandle<R>, id: u32, root: &Path) -> Result<(), Error> {
    let keeper = app.state::<Session>().keeper(id)?;
    let app = app.clone();
    let root = root.to_owned();
    std::thread::Builder::new()
        .name("gitgud-keeper".into())
        .spawn(move || {
            keeper.run(&app.state::<Session>(), &|news| {
                if let News::Locks { locks: Some(locks) } = &news
                    && let Err(e) = app.state::<LibraryStore>().record_locks(&root, locks)
                {
                    eprintln!("gitgud: cannot record the locks in the library: {e}");
                }
                crate::emit(&app, crate::REPO_NEWS, RepoNews { id, news: &news });
            });
        })
        .map(drop)
        .map_err(|e| Error::Read(format!("cannot start the background work: {e}")))
}

// `set_repo_shown` isn't async, so tab show/hide runs in the order the tabs sent them.

/// Shows or hides repo `id`'s tab: shown tabs run background work, hidden ones rest.
#[tauri::command]
pub fn set_repo_shown(
    session: State<'_, Session>,
    id: u32,
    shown: bool,
    lfs_prefetch: Option<bool>,
) -> Result<(), Error> {
    if shown {
        session.show(id, lfs_prefetch.unwrap_or(false))
    } else {
        session.hide(id);
        Ok(())
    }
}

#[tauri::command]
pub async fn refresh_locks(session: State<'_, Session>, id: u32) -> Result<(), Error> {
    session.refresh_locks(id)
}
