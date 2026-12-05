use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, Weak};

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
                if path == &routed && matches!(event.kind, EventKind::Create(_)) {
                    let _ = tx.send(Msg::LibraryCreated);
                } else if path.parent() == Some(routed.as_path())
                    && path.file_name().is_some_and(|n| n == OPEN_SCENES)
                {
                    let _ = tx.send(Msg::Scenes);
                }
            }
        };
        let watcher = Arc::new(Mutex::new(
            notify::recommended_watcher(handler).map_err(read_err)?,
        ));
        {
            let mut w = watcher.lock().expect("watcher lock");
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
                    .expect("watcher lock")
                    .watch(library, RecursiveMode::NonRecursive);
                // A folder that vanished again before we got here has nothing to watch.
                if let Err(e) = watched
                    && library.exists()
                {
                    eprintln!("gitgud: cannot watch {}: {e}", library.display());
                }
            }
            false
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
