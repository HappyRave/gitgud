use serde::Serialize;

use crate::merge::MergeState;
use crate::oplog::OpEntry;
use crate::rebase::RebaseState;
use crate::repo::Status;
use crate::sequencer::SequencerState;

/// Everything the repo view shows after a write or an outside change, read in one call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoState {
    /// When the read began, in the session's order: an answer with a lower one is out of date.
    pub read: u32,
    pub status: Status,
    pub merge: Option<MergeState>,
    pub rebase: Option<RebaseState>,
    pub sequencer: Option<SequencerState>,
    /// The action Ctrl+Z undoes.
    pub undo: Option<String>,
    /// The action Ctrl+Y redoes.
    pub redo: Option<String>,
}

/// What Ctrl+Z and Ctrl+Y would take back or do again, from the op log newest first: undo is
/// the newest entry not undone, redo the oldest of the undone entries above it.
#[must_use]
pub fn undo_redo(newest_first: &[OpEntry]) -> (Option<String>, Option<String>) {
    let done = newest_first.iter().position(|e| !e.undone);
    let undo = done.map(|i| newest_first[i].action.clone());
    let undone = &newest_first[..done.unwrap_or(newest_first.len())];
    let redo = undone.last().map(|e| e.action.clone());
    (undo, redo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(action: &str, undone: bool) -> OpEntry {
        OpEntry {
            id: 0,
            time: 0,
            action: action.into(),
            undone,
            paths: Vec::new(),
        }
    }

    #[test]
    fn nothing_to_undo_or_redo_in_an_empty_log() {
        assert_eq!(undo_redo(&[]), (None, None));
    }

    #[test]
    fn undo_is_the_newest_done_entry_and_redo_the_oldest_undone_above_it() {
        let log = [
            entry("third", true),
            entry("second", true),
            entry("first", false),
            entry("zeroth", true),
        ];
        assert_eq!(
            undo_redo(&log),
            (Some("first".into()), Some("second".into()))
        );
    }

    #[test]
    fn all_undone_leaves_only_redo() {
        let log = [entry("b", true), entry("a", true)];
        assert_eq!(undo_redo(&log), (None, Some("a".into())));
    }
}
