use gitgud_core::graph::Row;
use gitgud_core::history::{Action, HistoryPlan, Step};
use gitgud_core::merge::{ConflictSides, ConflictText, Side as MergeSide};
use gitgud_core::rebase::{RebasePlan, RebaseStep};
use gitgud_core::sequencer::SequencerStep;
use gitgud_core::session::{Opened, PlanPreview};
use gitgud_core::unity_merge::RowPick;

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PredictOp {
    Merge { branch: String },
    CherryPick { commit: String },
    Revert { commit: String },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MergeOp {
    Merge { branch: String },
    MergeAbort,
    MergeCommit { message: String },
    Rebase { onto: String },
    RebaseStep { step: RebaseStep },
    CherryPick { commit: String },
    RevertCommit { commit: String },
    SequencerStep { step: SequencerStep },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ConflictResolution {
    With { content: String, how: String },
    Side { side: MergeSide },
    PropertyMerge { picks: Vec<RowPick> },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HistoryEditOp {
    RunPlan {
        onto: String,
        base: String,
        steps: Vec<Step>,
        update_refs: bool,
    },
    RewordTip {
        commit: String,
        subject: String,
    },
    QuickEdit {
        commit: String,
        action: Action,
    },
}

session_cmd!(predict_conflicts(id: u32, op: PredictOp) -> Vec<String> => |s| {
    let git = &*s.git()?;
    let open = s.get(id)?;
    match op {
        PredictOp::Merge { branch } => open.repo.predict_merge(git, &branch),
        PredictOp::CherryPick { commit } => open.repo.predict_cherry_pick(git, &commit),
        PredictOp::Revert { commit } => open.repo.predict_revert(git, &commit),
    }
});
session_cmd!(repo_merge_op(id: u32, op: MergeOp) -> Opened => |s| match op {
    MergeOp::Merge { branch } => s.merge(id, &branch),
    MergeOp::MergeAbort => s.merge_abort(id),
    MergeOp::MergeCommit { message } => s.merge_commit(id, &message),
    MergeOp::Rebase { onto } => s.rebase(id, &onto),
    MergeOp::RebaseStep { step } => s.rebase_step(id, step),
    MergeOp::CherryPick { commit } => s.cherry_pick(id, &commit),
    MergeOp::RevertCommit { commit } => s.revert_commit(id, &commit),
    MergeOp::SequencerStep { step } => s.sequencer_step(id, step),
});
session_cmd!(conflict_text(id: u32, path: String) -> ConflictText => |s| {
    s.get(id)?.repo.conflict_text(&*s.git()?, &path)
});
session_cmd!(conflict_sides(id: u32, path: String) -> ConflictSides => |s| s.get(id)?.repo.conflict_sides(&path));
session_cmd!(resolve_conflict(id: u32, path: String, how: ConflictResolution) -> Opened => |s| match how {
    ConflictResolution::With { content, how } => s.resolve_with(id, &path, &content, &how),
    ConflictResolution::Side { side } => s.resolve_side(id, &path, side),
    ConflictResolution::PropertyMerge { picks } => s.resolve_property_merge(id, &path, &picks),
});
session_cmd!(predict_rebase(id: u32, onto: String) -> RebasePlan => |s| {
    s.get(id)?.repo.predict_rebase(&*s.git()?, &onto)
});
session_cmd!(history_plan(id: u32, from: String) -> HistoryPlan => |s| s.history_plan(id, &from));
session_cmd!(plan_preview(id: u32, onto: String, base: String, steps: Vec<Step>) -> PlanPreview => |s| {
    s.plan_preview(id, &onto, &base, &steps)
});
session_cmd!(preview_rows(id: u32, start: usize, count: usize) -> Vec<Row> => |s| s.preview_rows(id, start, count));
session_cmd!(plan_preview_end(id: u32) -> () => |s| s.plan_preview_end(id));
session_cmd!(predicted_file(id: u32, tree: String, path: String) -> String => |s| {
    s.get(id)?.repo.predicted_file(&*s.git()?, &tree, &path)
});
session_cmd!(history_edit(id: u32, op: HistoryEditOp) -> Opened => |s| match op {
    HistoryEditOp::RunPlan { onto, base, steps, update_refs } => s.run_plan(id, &onto, &base, &steps, update_refs),
    HistoryEditOp::RewordTip { commit, subject } => s.reword_tip(id, &commit, &subject),
    HistoryEditOp::QuickEdit { commit, action } => s.quick_edit(id, &commit, action),
});
