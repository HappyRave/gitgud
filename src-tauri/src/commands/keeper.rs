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

// `show_repo` and `hide_repo` aren't async, so they run in the order the tabs sent them.

/// Repo `id`'s tab is the one shown: its background work goes on, the others' rests.
#[tauri::command]
pub fn show_repo(session: State<'_, Session>, id: u32, lfs_prefetch: bool) -> Result<(), Error> {
    session.show(id, lfs_prefetch)
}

#[tauri::command]
pub fn hide_repo(session: State<'_, Session>, id: u32) {
    session.hide(id);
}

#[tauri::command]
pub async fn refresh_locks(session: State<'_, Session>, id: u32) -> Result<(), Error> {
    session.refresh_locks(id)
}
