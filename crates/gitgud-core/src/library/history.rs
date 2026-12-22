use std::collections::HashMap;

use super::{
    HistoryRollback, LibraryRepo, LibraryState, RepoSummary, RepoUndoEntry, StoreInner,
    UndoSnapshot,
};

const MAX_UNDO: usize = 100;

pub(super) fn capture_undo(action: &str, state: &LibraryState) -> UndoSnapshot {
    UndoSnapshot {
        action: action.to_owned(),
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

pub(super) fn restore_snapshot(state: &mut LibraryState, entry: UndoSnapshot) {
    let live: HashMap<String, (Option<i64>, Option<RepoSummary>)> = state
        .repos
        .drain(..)
        .map(|r| (r.id, (r.last_opened, r.cached)))
        .collect();
    state.folders = entry.folders;
    state.repos = entry
        .repos
        .into_iter()
        .map(|r| {
            let (last_opened, cached) = live.get(&r.id).cloned().unwrap_or((None, None));
            LibraryRepo {
                id: r.id,
                name: r.name,
                path: r.path,
                folder_id: r.folder_id,
                pinned: r.pinned,
                order: r.order,
                last_opened,
                cached,
            }
        })
        .collect();
}

pub(super) fn push_undo(
    guard: &mut StoreInner,
    action: String,
    mut before: UndoSnapshot,
) -> HistoryRollback {
    before.action = action;
    guard.undo_stack.push(before);
    let evicted = (guard.undo_stack.len() > MAX_UNDO).then(|| guard.undo_stack.remove(0));
    let prev_redo = std::mem::take(&mut guard.redo_stack);
    HistoryRollback::PushedUndo { evicted, prev_redo }
}

pub(super) fn apply_rollback(guard: &mut StoreInner, rollback: HistoryRollback) {
    match rollback {
        HistoryRollback::None => {}
        HistoryRollback::PushedUndo { evicted, prev_redo } => {
            guard.undo_stack.pop();
            if let Some(old) = evicted {
                guard.undo_stack.insert(0, old);
            }
            guard.redo_stack = prev_redo;
        }
        HistoryRollback::SwappedUndo { restored } => {
            guard.redo_stack.pop();
            guard.undo_stack.push(restored);
        }
        HistoryRollback::SwappedRedo { restored } => {
            guard.undo_stack.pop();
            guard.redo_stack.push(restored);
        }
    }
}
