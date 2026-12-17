use gitgud_core::graph::Row;
use gitgud_core::history::{Action, HistoryPlan, Step};
use gitgud_core::merge::{ConflictSides, ConflictText, Side as MergeSide};
use gitgud_core::rebase::{RebasePlan, RebaseStep};
use gitgud_core::sequencer::SequencerStep;
use gitgud_core::session::{Opened, PlanPreview};

session_cmd!(predict_merge(id: u32, branch: String) -> Vec<String> => |s| {
    s.get(id)?.repo.predict_merge(&*s.git()?, &branch)
});
session_cmd!(merge(id: u32, branch: String) -> Opened => |s| s.merge(id, &branch));
session_cmd!(conflict_text(id: u32, path: String) -> ConflictText => |s| {
    s.get(id)?.repo.conflict_text(&*s.git()?, &path)
});
session_cmd!(conflict_sides(id: u32, path: String) -> ConflictSides => |s| s.get(id)?.repo.conflict_sides(&path));
session_cmd!(resolve_with(id: u32, path: String, content: String, how: String) -> Opened => |s| {
    s.resolve_with(id, &path, &content, &how)
});
session_cmd!(resolve_side(id: u32, path: String, side: MergeSide) -> Opened => |s| s.resolve_side(id, &path, side));
session_cmd!(merge_abort(id: u32) -> Opened => |s| s.merge_abort(id));
session_cmd!(merge_commit(id: u32, message: String) -> Opened => |s| s.merge_commit(id, &message));
session_cmd!(predict_rebase(id: u32, onto: String) -> RebasePlan => |s| {
    s.get(id)?.repo.predict_rebase(&*s.git()?, &onto)
});
session_cmd!(rebase(id: u32, onto: String) -> Opened => |s| s.rebase(id, &onto));
session_cmd!(rebase_step(id: u32, step: RebaseStep) -> Opened => |s| s.rebase_step(id, step));
session_cmd!(predict_cherry_pick(id: u32, commit: String) -> Vec<String> => |s| {
    s.get(id)?.repo.predict_cherry_pick(&*s.git()?, &commit)
});
session_cmd!(predict_revert(id: u32, commit: String) -> Vec<String> => |s| {
    s.get(id)?.repo.predict_revert(&*s.git()?, &commit)
});
session_cmd!(cherry_pick(id: u32, commit: String) -> Opened => |s| s.cherry_pick(id, &commit));
session_cmd!(revert_commit(id: u32, commit: String) -> Opened => |s| s.revert_commit(id, &commit));
session_cmd!(sequencer_step(id: u32, step: SequencerStep) -> Opened => |s| s.sequencer_step(id, step));
session_cmd!(history_plan(id: u32, from: String) -> HistoryPlan => |s| s.history_plan(id, &from));
session_cmd!(plan_preview(id: u32, onto: String, base: String, steps: Vec<Step>) -> PlanPreview => |s| {
    s.plan_preview(id, &onto, &base, &steps)
});
session_cmd!(preview_rows(id: u32, start: usize, count: usize) -> Vec<Row> => |s| s.preview_rows(id, start, count));
session_cmd!(plan_preview_end(id: u32) -> () => |s| s.plan_preview_end(id));
session_cmd!(predicted_file(id: u32, tree: String, path: String) -> String => |s| {
    s.get(id)?.repo.predicted_file(&*s.git()?, &tree, &path)
});
session_cmd!(run_plan(id: u32, onto: String, base: String, steps: Vec<Step>, update_refs: bool) -> Opened => |s| {
    s.run_plan(id, &onto, &base, &steps, update_refs)
});
session_cmd!(reword_tip(id: u32, commit: String, subject: String) -> Opened => |s| s.reword_tip(id, &commit, &subject));
session_cmd!(quick_edit(id: u32, commit: String, action: Action) -> Opened => |s| s.quick_edit(id, &commit, action));
