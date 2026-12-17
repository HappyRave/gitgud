import type {
  CheckoutOption,
  CommitOptions_Deserialize,
  GraphOrder,
  HunkHeader,
  Hunk_Serialize,
  IgnoreScope,
  LineSelect,
  Mode,
  News_Serialize,
  PartialState_Serialize,
  Point,
  PullStrategy,
  ResetMode,
  Side,
} from "./bindings";
import { call } from "./client";

export type {
  BinaryMeta_Serialize as BinaryMeta,
  BinarySide_Serialize as BinarySide,
  BlameLine,
  BranchOp_Deserialize as BranchOp,
  BranchStack_Serialize as BranchStack,
  Branch_Serialize as Branch,
  Branches_Serialize as Branches,
  Change,
  ChangeStats,
  CheckoutOption,
  CommitDetail,
  CommitList,
  CommitOptions_Deserialize as CommitOptions,
  CompareCommit,
  Mode as CompareMode,
  Point as ComparePoint,
  Comparison_Serialize as Comparison,
  ConflictKind,
  Conflict_Serialize as Conflict,
  DiffTarget,
  EntryKind,
  Entry_Serialize as Entry,
  FileChange,
  FileCommit,
  FileDiff_Serialize as FileDiff,
  FileStat,
  Followed_Serialize as Followed,
  GraphOrder,
  Head,
  HunkHeader,
  Hunk_Serialize as Hunk,
  IgnoreScope,
  Inbox_Serialize as Inbox,
  LfsInfo_Serialize as LfsInfo,
  LfsLock,
  LfsPlan_Serialize as LfsPlan,
  Level,
  LineSelect,
  Line_Serialize as DiffLine,
  MetaIssue,
  MetaIssueKind,
  OpEntry,
  OpLogStats,
  Opened_Serialize as Opened,
  Overlap,
  OverlapFile,
  Pack,
  Part,
  PartialState_Serialize as PartialState,
  Parts,
  Person,
  Place,
  PlanFile,
  ProposalComment_Serialize as ProposalComment,
  ProposalOp_Deserialize as ProposalOp,
  ProposalStatus,
  ProposalSummary_Serialize as ProposalSummary,
  PullOutcome,
  PullResult_Serialize as PullResult,
  PullStrategy,
  PushCommit,
  PushInfo_Serialize as PushInfo,
  PushResult_Serialize as PushResult,
  RefLabel,
  ReflogEntry,
  Remote,
  RemoteTagOp,
  RepoRefsExtras_Serialize as RepoRefsExtras,
  RepoState_Serialize as RepoState,
  RepoStatusExtras_Serialize as RepoStatusExtras,
  ResetMode,
  RevertTarget,
  Reverted_Serialize as Reverted,
  Risk,
  RiskFlag,
  RowLayout_Serialize as RowLayout,
  Row_Serialize as Row,
  SceneShare,
  Segment_Serialize as Segment,
  Share,
  Side,
  StackLevel_Serialize as StackLevel,
  StashEntry_Serialize as StashEntry,
  StashOp_Deserialize as StashOp,
  StatsTarget,
  Status_Serialize as Status,
  TagInfo_Serialize as TagInfo,
  TagOp_Deserialize as TagOp,
  UnityInfo_Serialize as UnityInfo,
  UnityRepoSetupApply,
  UnityRepoSetupStatus_Serialize as UnityRepoSetupStatus,
  UnreadableProposal,
  WorktreeAction,
  WorktreeInfo_Serialize as WorktreeInfo,
} from "./bindings";

export const LFS_AUTO_FETCH_MAX_BYTES = 25 * 1024 * 1024;

export const hunkHeader = (h: Hunk_Serialize): HunkHeader => ({
  oldStart: h.oldStart,
  oldLines: h.oldLines,
  newStart: h.newStart,
  newLines: h.newLines,
});

/** What the backend's work on the shown repo found, for repo `id`'s view. */
export type RepoNews = { id: number } & News_Serialize;
export type NewsOf<K extends RepoNews["kind"]> = Extract<RepoNews, { kind: K }>;

export const gitInfo = () => call("git_info");
export const launchPath = () => call("launch_path");
export const openRepo = (path: string) => call("open_repo", { path });
export const closeRepo = (id: number) => call("close_repo", { id });
export const repoState = (id: number) => call("repo_state", { id });
export const repoRefsExtras = (id: number) => call("repo_refs_extras", { id });
export const repoStatusExtras = (id: number, includeStats = true) =>
  call("repo_status_extras", includeStats ? { id } : { id, includeStats: false });
export const graphRows = (id: number, start: number, count: number) => call("graph_rows", { id, start, count });
/** Rows matching `query` (subject, author, hash prefix, ref name), in graph order. */
export const graphFind = (id: number, query: string) => call("graph_find", { id, query });
/** Rows whose commit changed a file with `query` in its path; slow the first time on a long history. */
export const graphFindFiles = (id: number, query: string) => call("graph_find", { id, query, inFiles: true });
export const graphRowOf = (id: number, commit: string) => call("graph_row_of", { id, commit });
export const commitDetail = (id: number, commit: string) => call("commit_detail", { id, commit });
export const commitFileDiff = (id: number, commit: string, path: string, ignoreWhitespace?: boolean) =>
  call("file_diff", { id, target: { kind: "commit", commit }, path, ...(ignoreWhitespace ? { ignoreWhitespace: true } : {}) });
export const worktreeFileDiff = (id: number, path: string, side: Side, ignoreWhitespace?: boolean) =>
  call("file_diff", { id, target: { kind: "worktree", side }, path, ...(ignoreWhitespace ? { ignoreWhitespace: true } : {}) });
export const stageHunk = (id: number, path: string, hunk: HunkHeader) =>
  call("worktree_mutate", { id, action: { kind: "stageHunk", path, hunk } });
export const unstageHunk = (id: number, path: string, hunk: HunkHeader) =>
  call("worktree_mutate", { id, action: { kind: "unstageHunk", path, hunk } });
export const stageLines = (id: number, path: string, select: LineSelect) =>
  call("worktree_mutate", { id, action: { kind: "stageLines", path, select } });
export const unstageLines = (id: number, path: string, select: LineSelect) =>
  call("worktree_mutate", { id, action: { kind: "unstageLines", path, select } });
/** Undoable with Ctrl+Z: the work tree is snapshotted first. */
export const discard = (id: number, paths: string[]) => call("worktree_mutate", { id, action: { kind: "discard", paths } });
export const discardHunk = (id: number, path: string, hunk: HunkHeader) =>
  call("worktree_mutate", { id, action: { kind: "discardHunk", path, hunk } });
export const discardLines = (id: number, path: string, select: LineSelect) =>
  call("worktree_mutate", { id, action: { kind: "discardLines", path, select } });
export const refreshRepo = (id: number) => call("refresh_repo", { id });
/** Repo `id` is the one on screen: the backend fetches it, reads its locks and overlaps, and tells `repo-news`. */
export const showRepo = (id: number, lfsPrefetch: boolean) => call("set_repo_shown", { id, shown: true, lfsPrefetch });
export const hideRepo = (id: number) => call("set_repo_shown", { id, shown: false });
/** Every open repo gets `repo-changed` and refreshes into the new order. */
export const setGraphOrder = (order: GraphOrder) => call("set_graph_order", { order });
export const undo = (id: number) => call("revert_op", { id, target: { kind: "undo" } });
export const redo = (id: number) => call("revert_op", { id, target: { kind: "redo" } });
export const fetchRemotes = (id: number, prune = false) => call("fetch", prune ? { id, prune } : { id });
/** Newest first. */
export const opLog = (id: number) => call("op_log", { id });
/** Each branch's last commit time (Unix seconds), by full ref name. */
export const branchTimes = (id: number) => call("branch_times", { id });
/** Undoable with Ctrl+Z: switches back and restores the files it rewrote. */
export const checkout = (id: number, branch: string) => call("branch_op", { id, op: { kind: "checkout", branch } });
export const restoreTo = (id: number, entry: number) => call("revert_op", { id, target: { kind: "to", entry } });
export const restoreFiles = (id: number, entry: number) => call("restore_files", { id, entry });
export const cancelTask = (id: number) => call("cancel_task", { id });
export const pull = (id: number, strategy: PullStrategy, remember = false) => call("pull", { id, strategy, remember });
export const pushInfo = (id: number, remote?: string | null) => call("push_info", { id, remote: remote ?? null });
export const push = (
  id: number,
  remote: string,
  branch: string,
  remoteBranch: string | null,
  setUpstream: boolean,
  forceWithLease: boolean,
  unlock: string[],
) => call("push", { id, remote, branch, remoteBranch, setUpstream, forceWithLease, unlock });
export const deleteRemoteBranch = (id: number, remote: string, branch: string) =>
  call("branch_op", { id, op: { kind: "deleteRemote", remote, branch } });
export const createBranch = (id: number, name: string, at: string | null, checkout: boolean) =>
  call("branch_op", { id, op: { kind: "create", name, at, checkout } });
export const renameBranch = (id: number, oldName: string, newName: string) =>
  call("branch_op", { id, op: { kind: "rename", old: oldName, new: newName } });
export const deleteBranch = (id: number, name: string, force: boolean) =>
  call("branch_op", { id, op: { kind: "delete", name, force } });
export const setUpstream = (id: number, branch: string, upstream: string | null) =>
  call("branch_op", { id, op: { kind: "setUpstream", branch, upstream } });
export const checkoutRemote = (id: number, remoteBranch: string, localName: string) =>
  call("branch_op", { id, op: { kind: "checkoutRemote", remoteBranch, localName } });
export const checkoutOptions = (id: number, commit: string) => call("checkout_options", { id, commit });
export const checkoutOption = (id: number, option: CheckoutOption) =>
  call("branch_op", { id, op: { kind: "checkoutOption", option } });
export const stashAndCheckout = (id: number, option: CheckoutOption) =>
  call("branch_op", { id, op: { kind: "stashAndCheckout", option } });
export const stage = (id: number, paths: string[]) => call("worktree_mutate", { id, action: { kind: "stage", paths } });
export const unstage = (id: number, paths: string[]) => call("worktree_mutate", { id, action: { kind: "unstage", paths } });
export const commit = (id: number, message: string, options: CommitOptions_Deserialize = {}) =>
  call("commit", { id, message, ...options });
export const headCommitMessage = (id: number) => call("head_commit_message", { id });
export const resetRepo = (id: number, target: string, mode: ResetMode) => call("reset", { id, target, mode });
export const stashDetail = (id: number, index: number) => call("stash_detail", { id, index });
export const stashFileDiff = (id: number, index: number, path: string, ignoreWhitespace?: boolean) =>
  call("file_diff", { id, target: { kind: "stash", index }, path, ...(ignoreWhitespace ? { ignoreWhitespace: true } : {}) });
export const stashSave = (id: number, message: string | null, includeUntracked: boolean) =>
  call("stash_op", { id, op: { kind: "save", message, includeUntracked } });
export const stashFiles = (id: number, message: string | null, paths: string[]) =>
  call("stash_op", { id, op: { kind: "files", message, paths } });
export const ignorePath = (id: number, path: string, scope: IgnoreScope) => call("ignore_path", { id, path, scope });
export const stashApply = (id: number, index: number) => call("stash_op", { id, op: { kind: "apply", index } });
export const stashPop = (id: number, index: number) => call("stash_op", { id, op: { kind: "pop", index } });
export const stashDrop = (id: number, index: number) => call("stash_op", { id, op: { kind: "drop", index } });
export const prUrl = (id: number, branch: string) => call("pr_url", { id, branch });
export const unityMetaIssues = (id: number) => call("unity_meta_issues", { id });
export const commitStats = (id: number, commit: string) => call("diff_stats", { id, target: { kind: "commit", commit } });
export const stashStats = (id: number, index: number) => call("diff_stats", { id, target: { kind: "stash", index } });
export const unityCheckOpenAssets = (id: number, range: string) => call("unity_check_open_assets", { id, range });
export const unityRepoSetupStatus = (id: number) => call("unity_repo_setup", { id });
export const unityApplyRepoSetup = (id: number, writeGitignore: boolean, writeGitattributes: boolean) =>
  call("unity_repo_setup", { id, apply: { writeGitignore, writeGitattributes } });
/** The locks come as `repo-news`. */
export const refreshLocks = (id: number) => call("refresh_locks", { id });
export const lfsLock = (id: number, path: string) => call("lfs_set_lock", { id, path, locked: true });
export const lfsUnlock = (id: number, path: string, force = false) =>
  call("lfs_set_lock", { id, path, locked: false, force });
export const lfsLocksInPush = (id: number, remote: string, remoteBranch: string, branch: string) =>
  call("lfs_locks_in_push", { id, remote, remoteBranch, branch });
export const lfsFetchObject = (id: number, oid: string, size: number, path: string | null = null) =>
  call("lfs_fetch_object", { id, oid, size, path });
export const refreshIndex = (id: number) => call("refresh_index", { id });
export const staleOriginCommits = (id: number, upstream: string) => call("stale_origin_commits", { id, upstream });
export const createTag = (id: number, name: string, target: string | null = null, message: string | null = null) =>
  call("tag_op", { id, op: { kind: "create", name, target, message } });
export const deleteTag = (id: number, name: string) => call("tag_op", { id, op: { kind: "delete", name } });
export const pushTag = (id: number, remote: string, name: string) =>
  call("remote_tag_op", { id, op: { kind: "push", remote, name } });
export const deleteRemoteTag = (id: number, remote: string, name: string) =>
  call("remote_tag_op", { id, op: { kind: "delete", remote, name } });
export const fileHistory = (id: number, path: string, limit = 200) => call("file_history", { id, path, limit });
export const blameFile = (id: number, path: string, rev: string | null = null) =>
  call("blame_file", { id, path, rev });
export const opLogStats = (id: number) => call("op_log_maintenance", { id, prune: false });
export const opLogPrune = (id: number) => call("op_log_maintenance", { id, prune: true });
export const outsideReflog = (id: number, limit = 100) => call("outside_reflog", { id, limit });
export const proposalFileDiff = (id: number, proposalId: string, path: string) =>
  call("file_diff", { id, target: { kind: "proposal", proposalId }, path });
export const proposalApprove = (
  id: number,
  proposalId: string,
  selectedPaths: string[],
  message: string | null = null,
) => call("proposal_op", { id, op: { kind: "approve", proposalId, message, selectedPaths } });
export const proposalRequestChanges = (
  id: number,
  proposalId: string,
  comment: string,
  path: string | null = null,
) => call("proposal_request_changes", { id, proposalId, comment, path });
export const proposalReject = (id: number, proposalIds: string[], reason: string | null = null) =>
  call("proposal_op", { id, op: { kind: "reject", proposalIds, reason } });
/** Deletes a proposal that can't be read. */
export const proposalRemove = (id: number, proposalId: string) =>
  call("proposal_op", { id, op: { kind: "remove", proposalId } });
export const restack = (id: number, topBranch: string, onto: string) =>
  call("branch_op", { id, op: { kind: "restack", topBranch, onto } });
/** What `state` (null: the saved one, else the build's scenes) would download. */
export const lfsPartialPlan = (id: number, state: PartialState_Serialize | null) => call("lfs_partial_plan", { id, state });
/** Makes the repo partial with `state`, or whole again with null. */
export const lfsPartialApply = (id: number, state: PartialState_Serialize | null) => call("lfs_partial_apply", { id, state });
/** Saves `state` (null: the saved one) and downloads what it wants; only adds. Above `limit` bytes it waits. */
export const lfsPartialUpdate = (id: number, state: PartialState_Serialize | null, limit: number | null) =>
  call("lfs_partial_update", { id, state, limit });
export const lfsFollowScene = (id: number, scene: string) => call("lfs_follow_scene", { id, scene });
export const lfsPartialSaveSeen = (id: number, seen: string[]) => call("lfs_partial_save_seen", { id, seen });
/** Compares two points (R12 compare view). */
export const compare = (id: number, a: Point, b: Point, mode: Mode) =>
  call("compare", { id, a, b, mode });
export const compareStats = (id: number, from: Point, to: Point) =>
  call("diff_stats", { id, target: { kind: "compare", from, to } });
export const compareFileDiff = (id: number, from: Point, to: Point, path: string, ignoreWhitespace?: boolean) =>
  call("file_diff", {
    id,
    target: { kind: "compare", from, to },
    path,
    ...(ignoreWhitespace ? { ignoreWhitespace: true } : {}),
  });
export const compareUnityDiff = (id: number, from: Point, to: Point, path: string) =>
  call("unity_diff", { id, target: { kind: "compare", from, to }, path });
/** Takes `path` as it is at `rev` into the working copy, staged; undoable. */
export const takeVersion = (id: number, rev: string, path: string) => call("take_version", { id, rev, path });
/** Whether the overlap radar also checks the main branch in this repo (default on). */
export const overlapMainCheck = (id: number) => call("overlap_main_check", { id });
export const setOverlapMainCheck = (id: number, on: boolean) => call("overlap_main_check", { id, set: on });
export const proposeFromWorktree = (
  id: number,
  worktreePath: string,
  message: string,
  why: string | null = null,
  agent: string | null = null,
) => call("propose_from_worktree", { id, worktreePath, message, why, agent });
