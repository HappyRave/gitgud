use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, Weak};

use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::repo::{Error, read_err};
use crate::unity::find_unity_root;
use crate::watch::DEBOUNCE;

const OPEN_SCENES: &str = "LastSceneManagerSetup.txt";

/// Watches a Unity project's `Library/` (top level only) and calls back when
/// Unity rewrites the list of open scenes, which it does on every scene open.
/// A `Library/` created later (a fresh clone, a forced reimport) is watched from
/// then on. Stops when dropped.
pub struct UnityScenesWatcher {
    _watcher: Arc<Mutex<RecommendedWatcher>>,
}

enum Msg {
    Scenes,
    LibraryCreated,
}

impl UnityScenesWatcher {
    /// `None` when `repo_root` holds no Unity project.
    ///
    /// # Errors
    /// [`Error::Read`] when the OS watch can't be set up.
    pub fn start(
        repo_root: &Path,
        on_scenes: impl Fn() + Send + 'static,
    ) -> Result<Option<Self>, Error> {
        let Some(project) = find_unity_root(repo_root) else {
            return Ok(None);
        };
        let project = std::fs::canonicalize(&project).unwrap_or(project);
        let library = project.join("Library");
        let (tx, rx) = mpsc::channel();
        let routed = library.clone();
        let handler = move |event: notify::Result<Event>| {
            let Ok(event) = event else {
                return;
            };
            if matches!(event.kind, EventKind::Access(_)) {
                return;
            }
            for path in &event.paths {
                if same_path(path, &routed)
                    && matches!(
                        event.kind,
                        EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_))
                    )
                    && path.is_dir()
                {
                    let _ = tx.send(Msg::LibraryCreated);
                } else if path.parent().is_some_and(|p| same_path(p, &routed))
                    && path.file_name().is_some_and(is_open_scenes_name)
                {
                    let _ = tx.send(Msg::Scenes);
                }
            }
        };
        let watcher = Arc::new(Mutex::new(
            notify::recommended_watcher(handler).map_err(read_err)?,
        ));
        {
            let mut w = watcher
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            w.watch(&project, RecursiveMode::NonRecursive)
                .map_err(read_err)?;
            if library.is_dir() {
                w.watch(&library, RecursiveMode::NonRecursive)
                    .map_err(read_err)?;
            }
        }
        let weak = Arc::downgrade(&watcher);
        std::thread::Builder::new()
            .name("gitgud-scene-watch".into())
            .spawn(move || debounce(&rx, &weak, &library, &on_scenes))
            .map_err(read_err)?;
        Ok(Some(Self { _watcher: watcher }))
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    normalize_path(a) == normalize_path(b)
}

fn normalize_path(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = resolved.to_string_lossy();
    #[cfg(windows)]
    {
        let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
        stripped.replace('\\', "/").to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        s.into_owned()
    }
}

fn is_open_scenes_name(name: &std::ffi::OsStr) -> bool {
    let s = name.to_string_lossy();
    #[cfg(windows)]
    {
        s.eq_ignore_ascii_case(OPEN_SCENES)
    }
    #[cfg(not(windows))]
    {
        s == OPEN_SCENES
    }
}

fn debounce(
    rx: &mpsc::Receiver<Msg>,
    watcher: &Weak<Mutex<RecommendedWatcher>>,
    library: &Path,
    on_scenes: &dyn Fn(),
) {
    // True for a scenes change.
    let handle = |msg: Msg| match msg {
        Msg::Scenes => true,
        Msg::LibraryCreated => {
            if let Some(w) = watcher.upgrade() {
                let watched = w
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .watch(library, RecursiveMode::NonRecursive);
                // A folder that vanished again before we got here has nothing to watch.
                if let Err(e) = watched
                    && library.exists()
                {
                    eprintln!("gitgud: cannot watch {}: {e}", library.display());
                }
            }
            library.join(OPEN_SCENES).is_file()
        }
    };
    while let Ok(first) = rx.recv() {
        let mut scenes = handle(first);
        loop {
            match rx.recv_timeout(DEBOUNCE) {
                Ok(msg) => scenes |= handle(msg),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if scenes {
            on_scenes();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_paths_and_detects_scenes_when_library_created_with_file() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("Library");
        assert!(same_path(&lib, &lib));
        #[cfg(windows)]
        {
            let upper =
                std::path::PathBuf::from(lib.to_string_lossy().replace('\\', "/").to_uppercase());
            assert!(same_path(&lib, &upper));
            assert!(is_open_scenes_name(std::ffi::OsStr::new(
                "lastscenemanagersetup.txt"
            )));
        }
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join(OPEN_SCENES), "scene\n").unwrap();
        assert!(lib.join(OPEN_SCENES).is_file());
    }
}
