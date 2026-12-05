use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::repo::{Error, read_err};
use crate::unity::find_unity_root;
use crate::watch::DEBOUNCE;

const OPEN_SCENES: &str = "LastSceneManagerSetup.txt";

/// Watches a Unity project's `Library/` (top level only) and calls back when
/// Unity rewrites the list of open scenes, which it does on every scene open.
/// Stops when dropped.
pub struct UnityScenesWatcher {
    _watcher: RecommendedWatcher,
}

impl UnityScenesWatcher {
    /// `None` when `repo_root` holds no Unity project or its `Library/` doesn't
    /// exist yet (a fresh clone).
    ///
    /// # Errors
    /// [`Error::Read`] when the OS watch can't be set up.
    pub fn start(
        repo_root: &Path,
        on_scenes: impl Fn() + Send + 'static,
    ) -> Result<Option<Self>, Error> {
        let Some(library) = find_unity_root(repo_root).map(|p| p.join("Library")) else {
            return Ok(None);
        };
        if !library.is_dir() {
            return Ok(None);
        }
        let (tx, rx) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            if let Ok(event) = event
                && !matches!(event.kind, EventKind::Access(_))
                && event
                    .paths
                    .iter()
                    .any(|p| p.file_name().is_some_and(|n| n == OPEN_SCENES))
            {
                let _ = tx.send(());
            }
        })
        .map_err(read_err)?;
        watcher
            .watch(&library, RecursiveMode::NonRecursive)
            .map_err(read_err)?;
        std::thread::Builder::new()
            .name("gitgud-scene-watch".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    loop {
                        match rx.recv_timeout(DEBOUNCE) {
                            Ok(()) => {}
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    on_scenes();
                }
            })
            .map_err(read_err)?;
        Ok(Some(Self { _watcher: watcher }))
    }
}
