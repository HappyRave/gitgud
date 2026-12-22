use std::collections::HashMap;
use std::sync::Arc;

use super::{LibraryFolder, LibraryRepo, LibraryState, RepoSummary, StoreInner};

const MAX_UNDO: usize = 100;

#[derive(Debug)]
struct RepoUndoEntry {
    id: String,
    name: String,
    path: String,
    folder_id: Option<String>,
    pinned: bool,
    order: usize,
}

/// The folders and repositories around one change, and what the change was called.
#[derive(Debug)]
pub(super) struct UndoSnapshot {
    pub action: String,
    folders: Vec<LibraryFolder>,
    repos: Vec<RepoUndoEntry>,
}

impl UndoSnapshot {
    pub fn of(state: &LibraryState) -> Self {
        Self {
            action: String::new(),
            folders: state.folders.clone(),
            repos: state
                .repos
                .iter()
                .map(|r| RepoUndoEntry {
                    id: r.id.clone(),
                    name: r.name.clone(),
                    path: r.path.clone(),
                    folder_id: r.folder_id.clone(),
                    pinned: r.pinned,
                    order: r.order,
                })
                .collect(),
        }
    }

    fn named(mut self, action: String) -> Arc<Self> {
        self.action = action;
        Arc::new(self)
    }

    /// Puts the folders and repositories back, each repository keeping what was read of it since.
    fn restore(&self, state: &mut LibraryState) {
        let mut live: HashMap<String, (Option<i64>, Option<RepoSummary>)> = state
            .repos
            .drain(..)
            .map(|r| (r.id, (r.last_opened, r.cached)))
            .collect();
        state.folders.clone_from(&self.folders);
        state.repos = self
            .repos
            .iter()
            .map(|r| {
                let (last_opened, cached) = live.remove(&r.id).unwrap_or_default();
                LibraryRepo {
                    id: r.id.clone(),
                    name: r.name.clone(),
                    path: r.path.clone(),
                    folder_id: r.folder_id.clone(),
                    pinned: r.pinned,
                    order: r.order,
                    last_opened,
                    cached,
                }
            })
            .collect();
    }
}

impl StoreInner {
    /// Makes the change called `action` undoable, `before` being the Library ahead of it.
    pub(super) fn record(&mut self, action: String, before: UndoSnapshot) {
        self.undo_stack.push(before.named(action));
        if self.undo_stack.len() > MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// Takes the last change back. Returns whether there was one.
    pub(super) fn undo(&mut self) -> bool {
        swap(&mut self.state, &mut self.undo_stack, &mut self.redo_stack)
    }

    /// Makes the last undone change again. Returns whether there was one.
    pub(super) fn redo(&mut self) -> bool {
        swap(&mut self.state, &mut self.redo_stack, &mut self.undo_stack)
    }
}

/// Restores the last snapshot of `from`, leaving the way back on `to`.
fn swap(
    state: &mut LibraryState,
    from: &mut Vec<Arc<UndoSnapshot>>,
    to: &mut Vec<Arc<UndoSnapshot>>,
) -> bool {
    let Some(entry) = from.pop() else {
        return false;
    };
    to.push(UndoSnapshot::of(state).named(entry.action.clone()));
    entry.restore(state);
    true
}
