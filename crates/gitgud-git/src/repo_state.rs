use serde::Serialize;

use crate::merge::MergeState;
use crate::oplog::Drift;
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
    /// The files aren't read yet: `status` only names the branch.
    pub status_pending: bool,
    pub merge: Option<MergeState>,
    pub rebase: Option<RebaseState>,
    pub sequencer: Option<SequencerState>,
    /// The action Ctrl+Z undoes.
    pub undo: Option<String>,
    /// Why it can't, when the repo changed since in a way undoing would lose.
    pub undo_drift: Option<Drift>,
    /// The action Ctrl+Y redoes.
    pub redo: Option<String>,
}
