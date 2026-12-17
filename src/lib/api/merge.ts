import type { MergeSide, PlanStep_Deserialize, RebaseStep, RowPick_Deserialize, SequencerStep } from "./bindings";
import { call } from "./client";

export type {
  Action as PlanAction,
  AutoMergedItem_Serialize as AutoMergedItem,
  Chunk,
  ConflictResolution_Deserialize as ConflictResolution,
  ConflictSides_Serialize as ConflictSides,
  ConflictText,
  HistoryEditOp_Deserialize as HistoryEditOp,
  HistoryPlan_Serialize as HistoryPlan,
  MergeCheck_Serialize as MergeCheck,
  MergeOffer,
  MergeOp,
  MergeRow_Serialize as MergeRow,
  MergeSide,
  MergeState_Serialize as MergeState,
  Outcome as StepOutcome,
  PlanCommit,
  PlanPrediction_Serialize as PlanPrediction,
  PlanPreview_Serialize as PlanPreview,
  PlanStep_Deserialize as PlanStep,
  PredictOp,
  PropertyMerge_Serialize as PropertyMerge,
  RebasePlan_Serialize as RebasePlan,
  RebaseState_Serialize as RebaseState,
  RebaseStep,
  RowPick_Deserialize as RowPick,
  SequencerKind,
  SequencerState_Serialize as SequencerState,
  SequencerStep,
  StepConflict,
  StepPrediction_Serialize as StepPrediction,
  UnityIntegrityIssue_Serialize as UnityIntegrityIssue,
  UnityMergeFile_Serialize as UnityMergeFile,
  VerifyItem_Serialize as VerifyItem,
} from "./bindings";

export const predictCherryPick = (id: number, commit: string) =>
  call("predict_conflicts", { id, op: { kind: "cherryPick", commit } });
export const predictRevert = (id: number, commit: string) =>
  call("predict_conflicts", { id, op: { kind: "revert", commit } });
export const cherryPick = (id: number, commit: string) =>
  call("repo_merge_op", { id, op: { kind: "cherryPick", commit } });
export const revertCommit = (id: number, commit: string) =>
  call("repo_merge_op", { id, op: { kind: "revertCommit", commit } });
export const sequencerStep = (id: number, step: SequencerStep) =>
  call("repo_merge_op", { id, op: { kind: "sequencerStep", step } });
export const unitySetupAndRemerge = (id: number) => call("unity_setup_and_remerge", { id });
export const unityRemergeConflicts = (id: number) => call("unity_remerge_conflicts", { id });
export const unityConfirmVerify = (
  id: number,
  path: string,
  fileId: string | null,
  property: string | null,
  confirmed: boolean,
) => call("unity_confirm_verify", { id, path, fileId, property, confirmed });
export const propertyMergeOffer = (id: number, path: string) => call("property_merge_offer", { id, path });
export const propertyMerge = (id: number, path: string) => call("property_merge", { id, path });
export const propertyMergeCheck = (id: number, path: string, picks: RowPick_Deserialize[]) =>
  call("property_merge_validate", { id, path, picks, draft: false });
/** Keeps `path` merged with `picks` as the `draft` version the 3D viewer reads (R9's result pane). */
export const propertyMergeDraft = (id: number, path: string, picks: RowPick_Deserialize[]) =>
  call("property_merge_validate", { id, path, picks, draft: true });
export const resolvePropertyMerge = (id: number, path: string, picks: RowPick_Deserialize[]) =>
  call("resolve_conflict", { id, path, how: { kind: "propertyMerge", picks } });
export const unityPostMergeCheck = (id: number, paths: string[]) => call("unity_post_merge_check", { id, paths });
/** Files merging `branch` would leave conflicted; touches nothing. */
export const predictMerge = (id: number, branch: string) =>
  call("predict_conflicts", { id, op: { kind: "merge", branch } });
/** Clean merges commit at once; undoable with Ctrl+Z either way. */
export const merge = (id: number, branch: string) => call("repo_merge_op", { id, op: { kind: "merge", branch } });
export const conflictText = (id: number, path: string) => call("conflict_text", { id, path });
export const conflictSides = (id: number, path: string) => call("conflict_sides", { id, path });
/** `how` names the pick in the op log, e.g. "use both". */
export const resolveWith = (id: number, path: string, content: string, how: string) =>
  call("resolve_conflict", { id, path, how: { kind: "with", content, how } });
export const resolveSide = (id: number, path: string, side: MergeSide) =>
  call("resolve_conflict", { id, path, how: { kind: "side", side } });
export const mergeAbort = (id: number) => call("repo_merge_op", { id, op: { kind: "mergeAbort" } });
export const mergeCommit = (id: number, message: string) =>
  call("repo_merge_op", { id, op: { kind: "mergeCommit", message } });
/** What rebasing onto `onto` would do; touches nothing. */
export const predictRebase = (id: number, onto: string) => call("predict_rebase", { id, onto });
/** Stops on conflicts; undoable with Ctrl+Z at every step. */
export const rebase = (id: number, onto: string) => call("repo_merge_op", { id, op: { kind: "rebase", onto } });
export const rebaseStep = (id: number, step: RebaseStep) =>
  call("repo_merge_op", { id, op: { kind: "rebaseStep", step } });
/** The plan for editing the current branch from commit `from` up to HEAD. */
export const historyPlan = (id: number, from: string) => call("history_plan", { id, from });
/** Predicts the plan and lays out its graph preview, read with `previewRows`; touches nothing. */
export const planPreview = (id: number, onto: string, base: string, steps: PlanStep_Deserialize[]) =>
  call("plan_preview", { id, onto, base, steps });
export const previewRows = (id: number, start: number, count: number) => call("preview_rows", { id, start, count });
/** Drops the plan's preview graph and stops a prediction under way: the plan was closed. */
export const planPreviewEnd = (id: number) => call("plan_preview_end", { id });
/** A predicted file, conflict markers included. */
export const predictedFile = (id: number, tree: string, path: string) => call("predicted_file", { id, tree, path });
/** Runs the plan as one undoable rebase; stops on a conflict or an Edit step. */
export const runPlan = (id: number, onto: string, base: string, steps: PlanStep_Deserialize[], updateRefs: boolean) =>
  call("history_edit", { id, op: { kind: "runPlan", onto, base, steps, updateRefs } });
/** Renames the tip `commit`, keeping its body; refused once HEAD moved on. */
export const rewordTip = (id: number, commit: string, subject: string) =>
  call("history_edit", { id, op: { kind: "rewordTip", commit, subject } });
/** Folds a commit into its parent or drops it, at once; undoable. */
export const quickEdit = (id: number, commit: string, action: "fixup" | "drop") =>
  call("history_edit", { id, op: { kind: "quickEdit", commit, action } });
