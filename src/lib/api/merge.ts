import { call } from "./client";
import type { BinarySide, Conflict, Opened, Row, UnityInfo } from "./repo";

export interface VerifyItem {
  fileId: string;
  objectName: string;
  property: string;
  base: string | null;
  ours: string | null;
  theirs: string | null;
  merged: string | null;
  confirmed: boolean;
}

export interface AutoMergedItem {
  fileId: string;
  objectName: string;
  property: string;
  side: string;
  value: string | null;
}

export interface UnityMergeFile {
  path: string;
  verify: VerifyItem[];
  autoMerged: AutoMergedItem[];
}

/** R9: one change in a merge by property. */
export interface MergeRow {
  id: string;
  kind: "value" | "object" | "order";
  source: "yours" | "theirs" | "clash";
  fileId: string;
  objectPath: string;
  component: string;
  property: string;
  base: string | null;
  yours: string | null;
  theirs: string | null;
  /** As written in the file, for editing (E). */
  yoursRaw: string | null;
  theirsRaw: string | null;
  editable: boolean;
  /** Object rows: what each side did to it. Order rows: the list read each way. */
  yoursDetail: string[];
  theirsDetail: string[];
}

export interface PropertyMerge {
  path: string;
  /** Clashes first, then every one-sided change in file order. */
  rows: MergeRow[];
  yours: number;
  theirs: number;
  clashes: number;
  objects: number;
}

export type MergeOffer =
  | { kind: "ready"; yours: number; theirs: number; clashes: number; objects: number }
  | { kind: "needsFetch"; missing: { side: "base" | "yours" | "theirs"; oid: string; size: number }[] }
  | { kind: "unavailable"; reason: string };

/** A row's choice; rows without one keep the side that changed them. */
export interface RowPick {
  id: string;
  choice: "yours" | "theirs" | "custom";
  value: string | null;
}

export interface MergeCheck {
  unresolved: number;
  issues: UnityIntegrityIssue[];
}

export interface UnityIntegrityIssue {
  path: string;
  kind: string;
  fileId: string | null;
  detail: string;
}

export interface MergeState {
  /** The branch being merged in, when gitgud started the merge. */
  theirs: string | null;
  /** Prefilled commit message. */
  message: string;
  /** In list order: Unity YAML, code, binary; then path. */
  conflicts: Conflict[];
  /** Per-property Unity Smart Merge verification items (v1.0). */
  unityVerify?: UnityMergeFile[];
}

export type Chunk =
  | { kind: "same"; lines: string[] }
  | { kind: "conflict"; yours: string[]; base: string[]; theirs: string[] };

export interface ConflictText {
  chunks: Chunk[];
  finalNewline: boolean;
}

/** `null` sides were deleted. */
export interface ConflictSides {
  yours: BinarySide | null;
  theirs: BinarySide | null;
}

export type MergeSide = "yours" | "theirs";

export interface StepConflict {
  /** 1-based. */
  step: number;
  shortId: string;
  subject: string;
  paths: string[];
}

export interface RebasePlan {
  /** Commits that would be replayed. */
  commits: number;
  /** Commits on the target the branch doesn't have. */
  behind: number;
  conflict: StepConflict | null;
}

export interface RebaseState {
  branch: string;
  onto: string;
  /** 1-based, of `total`. */
  step: number;
  total: number;
  /** Subject of the commit being applied. */
  subject: string;
  conflicts: Conflict[];
  /** Stopped by an Edit step: Continue amends the commit with what is staged. */
  editing: boolean;
}

export type RebaseStep = "continue" | "skip" | "abort";

export type PlanAction = "pick" | "reword" | "edit" | "squash" | "fixup" | "drop";

export interface PlanCommit {
  id: string;
  shortId: string;
  subject: string;
  message: string;
  author: string;
  time: number;
  /** Pick, or fixup / squash for `fixup!` / `squash!` commits. */
  action: PlanAction;
}

export interface HistoryPlan {
  branch: string;
  /** Parent of the oldest commit: the plan replays onto it unless moved. */
  base: string;
  baseShort: string;
  baseSubject: string;
  /** Newest first, fixup! / squash! already moved under their target. */
  commits: PlanCommit[];
  /** Other local branches on one of the commits (`--update-refs`). */
  dependents: string[];
  /** The upstream, when it has some of these commits. */
  pushed: string | null;
}

export interface PlanStep {
  id: string;
  action: PlanAction;
  message?: string | null;
}

export type StepOutcome =
  | { kind: "clean" }
  | { kind: "afterConflict"; step: number }
  | { kind: "conflict"; paths: string[]; tree: string }
  | { kind: "dropped" };

export interface StepPrediction {
  id: string;
  /** 1-based, oldest first; null for a drop. */
  step: number | null;
  outcome: StepOutcome;
}

export interface PlanPrediction {
  /** Newest first. */
  steps: StepPrediction[];
  before: number;
  after: number;
  /** Files the result differs in from HEAD; null when a conflict leaves it open. */
  changed: number | null;
}

export interface PlanPreview {
  prediction: PlanPrediction;
  /** Rows of the preview graph (`preview_rows`). */
  rows: number;
}

export type SequencerKind = "cherryPick" | "revert";

export interface SequencerState {
  kind: SequencerKind;
  commit: string;
  shortId: string;
  subject: string;
  message: string;
  conflicts: Conflict[];
}

export type SequencerStep = "continue" | "abort";

export type PredictOp =
  | { kind: "merge"; branch: string }
  | { kind: "cherryPick"; commit: string }
  | { kind: "revert"; commit: string };

export type MergeOp =
  | { kind: "merge"; branch: string }
  | { kind: "mergeAbort" }
  | { kind: "mergeCommit"; message: string }
  | { kind: "rebase"; onto: string }
  | { kind: "rebaseStep"; step: RebaseStep }
  | { kind: "cherryPick"; commit: string }
  | { kind: "revertCommit"; commit: string }
  | { kind: "sequencerStep"; step: SequencerStep };

export type ConflictResolution =
  | { kind: "with"; content: string; how: string }
  | { kind: "side"; side: MergeSide }
  | { kind: "propertyMerge"; picks: RowPick[] };

export type HistoryEditOp =
  | { kind: "runPlan"; onto: string; base: string; steps: PlanStep[]; updateRefs: boolean }
  | { kind: "rewordTip"; commit: string; subject: string }
  | { kind: "quickEdit"; commit: string; action: "fixup" | "drop" };

export interface MergeCommands {
  predict_conflicts: { args: { id: number; op: PredictOp }; result: string[] };
  repo_merge_op: { args: { id: number; op: MergeOp }; result: Opened };
  unity_setup_and_remerge: { args: { id: number }; result: { opened: Opened; unity: UnityInfo } };
  unity_remerge_conflicts: { args: { id: number }; result: Opened };
  unity_confirm_verify: {
    args: { id: number; path: string; fileId?: string | null; property?: string | null; confirmed: boolean };
    result: Opened;
  };
  property_merge_offer: { args: { id: number; path: string }; result: MergeOffer };
  property_merge: { args: { id: number; path: string }; result: PropertyMerge };
  property_merge_validate: { args: { id: number; path: string; picks: RowPick[]; draft: boolean }; result: MergeCheck };
  unity_post_merge_check: { args: { id: number; paths: string[] }; result: UnityIntegrityIssue[] };
  conflict_text: { args: { id: number; path: string }; result: ConflictText };
  conflict_sides: { args: { id: number; path: string }; result: ConflictSides };
  resolve_conflict: { args: { id: number; path: string; how: ConflictResolution }; result: Opened };
  predict_rebase: { args: { id: number; onto: string }; result: RebasePlan };
  history_plan: { args: { id: number; from: string }; result: HistoryPlan };
  plan_preview: { args: { id: number; onto: string; base: string; steps: PlanStep[] }; result: PlanPreview };
  preview_rows: { args: { id: number; start: number; count: number }; result: Row[] };
  plan_preview_end: { args: { id: number }; result: null };
  predicted_file: { args: { id: number; tree: string; path: string }; result: string };
  history_edit: { args: { id: number; op: HistoryEditOp }; result: Opened };
}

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
export const propertyMergeCheck = (id: number, path: string, picks: RowPick[]) =>
  call("property_merge_validate", { id, path, picks, draft: false });
/** Keeps `path` merged with `picks` as the `draft` version the 3D viewer reads (R9's result pane). */
export const propertyMergeDraft = (id: number, path: string, picks: RowPick[]) =>
  call("property_merge_validate", { id, path, picks, draft: true });
export const resolvePropertyMerge = (id: number, path: string, picks: RowPick[]) =>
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
export const planPreview = (id: number, onto: string, base: string, steps: PlanStep[]) =>
  call("plan_preview", { id, onto, base, steps });
export const previewRows = (id: number, start: number, count: number) => call("preview_rows", { id, start, count });
/** Drops the plan's preview graph and stops a prediction under way: the plan was closed. */
export const planPreviewEnd = (id: number) => call("plan_preview_end", { id });
/** A predicted file, conflict markers included. */
export const predictedFile = (id: number, tree: string, path: string) => call("predicted_file", { id, tree, path });
/** Runs the plan as one undoable rebase; stops on a conflict or an Edit step. */
export const runPlan = (id: number, onto: string, base: string, steps: PlanStep[], updateRefs: boolean) =>
  call("history_edit", { id, op: { kind: "runPlan", onto, base, steps, updateRefs } });
/** Renames the tip `commit`, keeping its body; refused once HEAD moved on. */
export const rewordTip = (id: number, commit: string, subject: string) =>
  call("history_edit", { id, op: { kind: "rewordTip", commit, subject } });
/** Folds a commit into its parent or drops it, at once; undoable. */
export const quickEdit = (id: number, commit: string, action: "fixup" | "drop") =>
  call("history_edit", { id, op: { kind: "quickEdit", commit, action } });
