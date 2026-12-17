use std::path::Path;
use std::sync::Mutex;

use gitgud_core::clone::clone_into_library;
use gitgud_core::find_repos::{FoundRepos, UserFolders, find_repos};
use gitgud_core::jobs::{JobKind, JobSpec};
use gitgud_core::launch;
use gitgud_core::library::{
    AddRepoEntry, DEFAULT_SCAN_DEPTH, LibrarySnapshot, LibraryStore, OpenTabState, RepoSummary,
    ScanResult, scan_folder as core_scan_folder,
};
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use gitgud_core::sync::lock;
use gitgud_core::task::{Cancel, Progress};
use tauri::{AppHandle, Manager, Runtime, State};

pub(crate) const TABS_PAUSE: std::time::Duration = std::time::Duration::from_millis(500);

/// When the open tabs are next written; set while a writer waits for it.
#[derive(Default)]
pub struct TabsDue(Mutex<Option<std::time::Instant>>);

#[derive(Default)]
pub struct ActiveClone(pub(crate) Mutex<Option<Cancel>>);

#[derive(Default)]
pub struct ActiveFetchMany(pub(crate) Mutex<Option<Cancel>>);

struct ClearCancel<'a>(&'a Mutex<Option<Cancel>>);

impl Drop for ClearCancel<'_> {
    fn drop(&mut self) {
        *lock(self.0) = None;
    }
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FetchManyProgress {
    done: usize,
    total: usize,
    path: String,
    error: Option<String>,
}

fn claim_cancel(slot: &Mutex<Option<Cancel>>, busy_msg: &str) -> Result<Cancel, Error> {
    let mut g = lock(slot);
    if g.is_some() {
        return Err(Error::Refused(busy_msg.into()));
    }
    let cancel = Cancel::default();
    *g = Some(cancel.clone());
    Ok(cancel)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn clone_repo<R: Runtime>(
    app: AppHandle<R>,
    url: String,
    dest: String,
    folder_path: Option<String>,
    long_paths: bool,
    lfs_partial: Option<bool>,
) -> Result<String, Error> {
    crate::blocking(app, move |app| {
        let (session, library, active) = (
            app.state::<Session>(),
            app.state::<LibraryStore>(),
            app.state::<ActiveClone>(),
        );
        let cancel = claim_cancel(&active.0, "a clone is already in progress")?;
        let _clear = ClearCancel(&active.0);
        let git = &*session.git()?;
        let dest = Path::new(&dest);
        let name = dest.file_name().map_or_else(
            || dest.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let spec = JobSpec::new(JobKind::Clone, format!("Clone {name}"))
            .root(dest)
            .cancel(cancel.clone());
        session.jobs().run(spec, |job| {
            clone_into_library(
                git,
                &library,
                &url,
                dest,
                folder_path,
                long_paths,
                lfs_partial.unwrap_or(false),
                &cancel,
                &mut |p: Progress| {
                    job.progress(&p);
                    crate::emit(app, crate::CLONE_PROGRESS, p);
                },
            )
        })
    })
    .await
}

#[tauri::command]
pub async fn cancel_clone(active: State<'_, ActiveClone>) -> Result<bool, Error> {
    if let Some(cancel) = lock(&active.0).as_ref() {
        cancel.cancel();
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub async fn fetch_many<R: Runtime>(
    app: AppHandle<R>,
    paths: Vec<String>,
) -> Result<Vec<RepoSummary>, Error> {
    crate::blocking(app, move |app| {
        let (session, library, active) = (
            app.state::<Session>(),
            app.state::<LibraryStore>(),
            app.state::<ActiveFetchMany>(),
        );
        let cancel = claim_cancel(&active.0, "a multi-repo fetch is already in progress")?;
        let _clear = ClearCancel(&active.0);
        session.fetch_paths(&library, &paths, &cancel, |u| {
            crate::emit(
                app,
                crate::FETCH_MANY_PROGRESS,
                FetchManyProgress {
                    done: u.done,
                    total: u.total,
                    path: u.path,
                    error: u.error,
                },
            );
        })
    })
    .await
}

library_cmd!(library_load() -> LibrarySnapshot => |l| l.snapshot());
library_cmd!(library_reveal() -> () => |l| {
    let file = l.file();
    launch::spawn(&launch::reveal(file.parent().unwrap_or(file), file))
});
/// The repositories already on this PC. A Library kept outside the app's own folder (tests,
/// `GITGUD_LIBRARY`) looks beside its file only, as if that were the home folder.
#[tauri::command]
pub async fn library_find_repos<R: Runtime>(app: AppHandle<R>) -> Result<FoundRepos, Error> {
    crate::blocking(app, |app| {
        let library = app.state::<LibraryStore>();
        let folder = library.file().parent().unwrap_or(Path::new("."));
        let paths = app.path();
        let user = match paths.home_dir() {
            Ok(home) if paths.app_data_dir().is_ok_and(|own| own == folder) => UserFolders {
                home,
                documents: paths.document_dir().ok(),
                local_data: paths.local_data_dir().ok(),
            },
            _ => UserFolders {
                home: folder.to_path_buf(),
                documents: None,
                local_data: None,
            },
        };
        Ok(find_repos(&user))
    })
    .await
}
#[tauri::command]
pub async fn library_summaries<R: Runtime>(
    app: AppHandle<R>,
    paths: Vec<String>,
) -> Result<Vec<RepoSummary>, Error> {
    crate::blocking(app, move |app| {
        app.state::<Session>()
            .library_summaries(&app.state::<LibraryStore>(), &paths)
    })
    .await
}
library_cmd!(library_add_repos(entries: Vec<AddRepoEntry>) -> LibrarySnapshot => |l| l.add_repos(&entries));
library_cmd!(library_remove_repo(id: String) -> LibrarySnapshot => |l| l.remove_repo(&id));
library_cmd!(library_locate_repo(id: String, new_path: String) -> LibrarySnapshot => |l| l.locate_repo(&id, &new_path));
library_cmd!(library_move_repo(id: String, folder_id: Option<String>, order: usize) -> LibrarySnapshot => |l| {
    l.move_repo(&id, folder_id, order)
});
library_cmd!(library_pin_repo(id: String, pinned: bool) -> LibrarySnapshot => |l| l.pin_repo(&id, pinned));
library_cmd!(library_create_folder(name: String, parent_id: Option<String>) -> LibrarySnapshot => |l| {
    l.create_folder(&name, parent_id)
});
library_cmd!(library_rename_folder(id: String, name: String) -> LibrarySnapshot => |l| l.rename_folder(&id, &name));
library_cmd!(library_delete_folder(id: String) -> LibrarySnapshot => |l| l.delete_folder(&id));
library_cmd!(library_move_folder(id: String, parent_id: Option<String>, order: usize) -> LibrarySnapshot => |l| {
    l.move_folder(&id, parent_id, order)
});
/// Keeps the tabs at once and writes them [`TABS_PAUSE`] after the last change, so a run
/// of switches is one save by one waiting thread.
#[tauri::command]
pub async fn library_save_tabs<R: Runtime>(
    app: AppHandle<R>,
    tabs: OpenTabState,
) -> Result<(), Error> {
    crate::blocking(app, move |app| {
        app.state::<LibraryStore>().save_tabs(tabs)?;
        let waiting = lock(&app.state::<TabsDue>().0)
            .replace(std::time::Instant::now() + TABS_PAUSE)
            .is_some();
        if !waiting {
            let app = app.clone();
            std::thread::spawn(move || {
                let tabs_due = app.state::<TabsDue>();
                loop {
                    let wait = {
                        let mut due = lock(&tabs_due.0);
                        let left = due
                            .map(|d| d.saturating_duration_since(std::time::Instant::now()))
                            .filter(|l| !l.is_zero());
                        let Some(left) = left else {
                            *due = None;
                            break;
                        };
                        left
                    };
                    std::thread::sleep(wait);
                }
                flush_library(&app);
            });
        }
        Ok(())
    })
    .await
}

pub(crate) fn flush_library<R: Runtime>(app: &AppHandle<R>) {
    if let Err(e) = app.state::<LibraryStore>().flush() {
        eprintln!("gitgud: cannot save the open tabs: {e}");
    }
}
library_cmd!(library_undo() -> LibrarySnapshot => |l| l.undo());
library_cmd!(library_redo() -> LibrarySnapshot => |l| l.redo());
library_cmd!(scan_folder(root: String) -> ScanResult => |l| {
    let existing = l.existing_paths()?;
    core_scan_folder(Path::new(&root), &existing, DEFAULT_SCAN_DEPTH)
});
library_cmd!(library_rescan_folder(folder_id: String) -> ScanResult => |l| {
    l.rescan_folder(&folder_id, DEFAULT_SCAN_DEPTH)
});
library_cmd!(library_apply_scan(entries: Vec<AddRepoEntry>, remove_ids: Vec<String>) -> LibrarySnapshot => |l| {
    l.apply_scan(&entries, &remove_ids)
});
