import type { WireFailure } from "$lib/failure";
import { call } from "./client";
import type { MergeState, RebaseState, SequencerState } from "./merge";
import type { GitInfo } from "./settings";
import type { UnityYamlDiff } from "./viewers";

export type Head = { kind: "branch"; name: string } | { kind: "unborn"; name: string } | { kind: "detached"; id: string };

export type Change = "added" | "modified" | "deleted" | "typeChange";

export interface Entry {
  path: string;
  kind: "tracked" | "untracked" | "conflicted";
  index: Change | null;
  worktree: Change | null;
  /** Stored through LFS; left out when not. */
  lfs?: true;
}

export interface Status {
  root: string;
  head: Head;
  entries: Entry[];
}

/** What the repo view shows after every write or outside change. */
export interface RepoState {
  /** When the read began, in the backend's order: an answer with a lower one is out of date. */
  read: number;
  status: Status;
  merge: MergeState | null;
  rebase: RebaseState | null;
  sequencer: SequencerState | null;
  /** The action Ctrl+Z undoes. */
  undo: string | null;
  /** The action Ctrl+Y redoes. */
  redo: string | null;
}

/** Graph rows: `git log --date-order` or `--topo-order` ("ancestor"). */
export type GraphOrder = "date" | "ancestor";

export interface Opened {
  id: number;
  root: string;
  /** Graph rows, the working-copy row included. */
  rows: number;
  /** Bumped each time the graph is rebuilt: cached rows are stale. */
  graphVersion: number;
  graphOrder?: GraphOrder;
  /** What an open, a write or a refresh leaves; none when only refs were read again. */
  state?: RepoState | null;
  /** A refresh saw refs or the repo's config move: the ref-based panels read again. */
  refsMoved?: boolean;
}

export type RefLabel =
  | { kind: "head" }
  | { kind: "branch"; name: string; current: boolean }
  | { kind: "remote"; name: string }
  | { kind: "tag"; name: string }
  | { kind: "stash"; name: string }
  | { kind: "proposal"; name: string };

export interface Segment {
  from: number;
  to: number;
  part: "top" | "bottom" | "through";
  /** Plan previews dash the planned result and fade what it replaces; absent is solid. */
  stroke?: "dashed" | "faded";
}

export interface RowLayout {
  node: number;
  segments: Segment[];
  overflow: boolean;
}

export interface Row {
  id: string;
  shortId: string;
  subject: string;
  author: string;
  /** Author time, seconds since the Unix epoch. */
  time: number;
  labels: RefLabel[];
  wip: boolean;
  /** On a plan preview's planned commit: what the plan does to it ("reworded"…). */
  after?: string | null;
  /** On a plan preview: a commit the plan replaces. */
  faded?: boolean;
  /** Stash index (`stash@{n}`) when this row is a stash. */
  stash?: number;
  /** Proposal id when this row is an active agent proposal ghost commit. */
  proposal?: string | null;
  place: Place;
  /** Its first parent's place, which a fixup rewrites too. */
  parentPlace: Place;
  layout: RowLayout;
}

/**
 * Where a commit stands in the checked-out history: not in it, on it with no merge from HEAD down
 * (`first` when it has no parent), or a merge or below one.
 */
export type Place = "elsewhere" | "straight" | "first" | "behindMerge";

export interface Person {
  name: string;
  email: string;
  /** Seconds since the Unix epoch. */
  time: number;
}

export interface FileChange {
  path: string;
  change: Change;
}

export interface CommitDetail {
  id: string;
  shortId: string;
  subject: string;
  body: string;
  author: Person;
  committer: Person;
  parents: string[];
  /** Against the first parent, no rename detection, sorted by path. */
  files: FileChange[];
}

export interface DiffLine {
  kind: "context" | "added" | "removed";
  old: number | null;
  new: number | null;
  text: string;
}

export interface Hunk {
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
  lines: DiffLine[];
}

export interface BinarySide {
  size: number;
  lfs: boolean;
  oid?: string | null;
  hydrated?: boolean;
}

export interface BinaryMeta {
  before: BinarySide | null;
  after: BinarySide | null;
}

export interface FileDiff {
  path: string;
  binary: boolean;
  hunks: Hunk[];
  binaryMeta?: BinaryMeta | null;
}

export const LFS_AUTO_FETCH_MAX_BYTES = 25 * 1024 * 1024;

export interface Branch {
  /** Short name, e.g. `feature/login`. */
  name: string;
  current: boolean;
  /** e.g. `origin/main`. */
  upstream: string | null;
  ahead: number;
  behind: number;
}

export interface Remote {
  name: string;
  /** e.g. `origin/main`. */
  branches: string[];
}

export interface Branches {
  local: Branch[];
  remotes: Remote[];
  /** When the repo last fetched, seconds since the Unix epoch; `null` if never. */
  fetched: number | null;
}

/** One way to check out a commit double-clicked in the history, as `checkout_options` lists them. */
export type CheckoutOption =
  | { kind: "switch"; branch: string }
  /** `taken`: a branch named `local` tracks something else, so the name must be chosen. */
  | { kind: "track"; remote: string; local: string; taken: boolean }
  | { kind: "fastForward"; branch: string; remote: string }
  | { kind: "detach"; commit: string };

export interface OpEntry {
  id: number;
  /** Seconds since the Unix epoch. */
  time: number;
  action: string;
  undone: boolean;
  /** Files a destructive action (a discard) changed. */
  paths: string[];
}

export interface Reverted {
  opened: Opened;
  /** The action undone or redone, e.g. `Stage a.txt`. */
  action: string;
}

export type ConflictKind = "unityYaml" | "code" | "binary";

export interface Conflict {
  path: string;
  kind: ConflictKind;
  /** Stored in git LFS. */
  lfs?: boolean;
  /** Staged since the merge stopped. */
  resolved: boolean;
  /** How gitgud resolved it ("keep theirs", "use both"...); kept across reopens. */
  how?: string | null;
}

export type MetaIssueKind = "missingMeta" | "orphanMeta" | "guidCollision" | "caseMismatch";

export interface MetaIssue {
  kind: MetaIssueKind;
  path: string;
  detail: string;
}

export interface UnityInfo {
  isUnity: boolean;
  projectRoot: string | null;
  editorOpen: boolean;
  editorVersion: string | null;
  smartMergeConfigured: boolean;
  smartMergeToolPath: string | null;
  detectedEditors: string[];
}

export interface UnityRepoSetupStatus {
  isUnity: boolean;
  hasGitignore: boolean;
  gitignoreMissing: string[];
  hasGitattributes: boolean;
  gitattributesMissing: string[];
  forceTextOk: boolean;
  serializationMode: number | null;
}

export interface LfsInfo {
  installed: boolean;
  version: string | null;
  /** Some attributes file sends files through LFS. */
  tracked: boolean;
  supportsLocks: boolean;
  locksUnsupportedReason: string | null;
}

export interface LfsLock {
  id: string;
  path: string;
  owner: string;
  lockedAt: string;
  ours: boolean;
}

export interface TagInfo {
  name: string;
  target: string;
  shortTarget: string;
  annotated: boolean;
  message: string | null;
  time: number;
}

export interface FileCommit {
  id: string;
  shortId: string;
  subject: string;
  author: string;
  time: number;
  change: string;
  /** The file's path in this commit, before any later rename. */
  path: string;
}

export interface BlameLine {
  lineNo: number;
  commit: string;
  shortCommit: string;
  author: string;
  time: number;
  summary: string;
  text: string;
}

export interface OpLogStats {
  entryCount: number;
  totalBytes: number;
  prunableCount: number;
  reclaimableBytes: number;
}

export interface ReflogEntry {
  id: string;
  shortId: string;
  selector: string;
  action: string;
  time: number;
}

export type PullStrategy = "auto" | "ffOnly" | "merge" | "rebase";

export type PullOutcome =
  | { kind: "upToDate" }
  | { kind: "fastForwarded" }
  | { kind: "merged" }
  | { kind: "rebased" }
  | { kind: "conflicts" }
  | { kind: "diverged"; ahead: number; behind: number; upstream: string };

export interface PullResult {
  opened: Opened;
  outcome: PullOutcome;
  /** What a partial repo downloaded for its scenes, or left waiting. */
  lfs?: Followed | null;
}

export interface PushResult {
  opened: Opened;
  /** The files it was asked to unlock but couldn't. */
  stillLocked: string[];
}

export interface PushCommit {
  shortId: string;
  subject: string;
}

export interface PushInfo {
  branch: string;
  remote: string | null;
  remoteBranch: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  needsForce: boolean;
  commits: PushCommit[];
  remotes: string[];
  prUrl: string | null;
}

export type ResetMode = "soft" | "mixed" | "hard";
/** What "Ignore…" adds to .gitignore for an untracked file. */
export type IgnoreScope = "file" | "folder" | "extension";

export interface StashEntry {
  index: number;
  id: string;
  shortId: string;
  message: string;
  branch: string;
  time: number;
  parentId: string;
  /** The branch "Stash and switch" was switching to when it made this stash. */
  leftFor?: string;
}

export interface CommitOptions {
  amend?: boolean;
  signoff?: boolean;
  noVerify?: boolean;
}

/** Staged: HEAD → index. Unstaged: index → work tree. */
export type Side = "staged" | "unstaged";

/** A hunk's `@@` numbers; Rust refuses the action if the diff moved since. */
export type HunkHeader = Pick<Hunk, "oldStart" | "oldLines" | "newStart" | "newLines">;

export const hunkHeader = (h: Hunk): HunkHeader => ({
  oldStart: h.oldStart,
  oldLines: h.oldLines,
  newStart: h.newStart,
  newLines: h.newLines,
});

export interface LineSelect {
  hunk: HunkHeader;
  lines: number[];
}

export type ProposalStatus = "pending" | "changesRequested" | "approved" | "rejected" | "withdrawn";

export interface RiskFlag {
  kind: string;
  path: string;
  detail: string;
}

export interface ProposalComment {
  id: string;
  author: string;
  text: string;
  path: string | null;
  time: number;
}

export interface ProposalSummary {
  id: string;
  commitId: string;
  shortCommit: string;
  baseId: string;
  message: string;
  why: string;
  agent: string;
  status: ProposalStatus;
  createdAt: number;
  updatedAt: number;
  files: string[];
  riskFlags: RiskFlag[];
  comments: ProposalComment[];
  headMoved: boolean;
}

/** A stored proposal that doesn't read: damaged, or written by a newer gitgud. */
export interface UnreadableProposal {
  id: string;
  reason: string;
}

export interface Inbox {
  proposals: ProposalSummary[];
  unreadable: UnreadableProposal[];
}

export interface StackLevel {
  branch: string;
  base: string;
  commits: number;
  current: boolean;
  needsRestack: boolean;
  prUrl: string | null;
}

export interface BranchStack {
  root: string;
  levels: StackLevel[];
}

/** What a partial repo keeps downloaded (R10-B, R17, R18). */
export interface PartialState {
  /** Follow the scenes enabled in Build Settings. */
  buildScenes: boolean;
  /** More scenes or prefabs, repo paths. */
  scenes: string[];
  /** Packs, folders and files downloaded whole, kept until removed. */
  kept: string[];
  /** Scenes switched off. */
  off: string[];
  /** Packs set to Lean: their meshes come down only when a scene uses them. */
  lean: string[];
  /** Packs seen in the dialog; any other is new. */
  seen: string[];
}

export interface Share {
  bytes: number;
  files: number;
}

/** Why an LFS file is downloaded, or that it isn't (R18's five colours). */
export type Part = "scenes" | "always" | "kept" | "shapes" | "cloud";
export type Parts = Record<Part, Share>;
/** How much of a pack comes down. */
export type Level = "lean" | "auto" | "all";

export interface PlanFile {
  path: string;
  bytes: number;
  part: Part;
  onDisk: boolean;
  /** Changed in the working copy or in a commit not pushed yet. */
  edited: boolean;
  /** Index into `LfsPlan.packs`. */
  pack: number;
}

export interface SceneShare {
  path: string;
  build: boolean;
  on: boolean;
  edited: boolean;
  /** Open in Unity now. */
  open: boolean;
  /** LFS bytes only this scene brings (switched off: what it would add). */
  alone: Share;
}

export interface Pack {
  path: string;
  level: Level;
  total: Share;
  parts: Parts;
  onDisk: Share;
  /** Downloaded but not wanted: what "Free" gives back. */
  freeable: Share;
  /** Every model file in the pack. */
  meshes: Share;
  usedBy: string[];
  new: boolean;
  sandbox: boolean;
  /** Up to three prefabs, for the card's pictures. */
  prefabs: string[];
}

export interface LfsPlan {
  /** A partial state is saved for the repo. */
  partial: boolean;
  state: PartialState;
  buildScenes: string[];
  allScenes: string[];
  total: Share;
  parts: Parts;
  onDisk: Share;
  /** Downloaded but not wanted: what "Free" gives back. */
  freeable: Share;
  /** Wanted but not downloaded yet. */
  toDownload: Share;
  scenes: SceneShare[];
  /** Largest first. */
  packs: Pack[];
  files: PlanFile[];
  missing: string[];
  fetchedToRead: number;
  /** Unity has the project open: "Free" waits until it closes. */
  unityOpen: boolean;
}

/** What a follow downloaded, or left waiting above its limit. */
export interface Followed {
  downloaded: Share;
  waiting: Share;
  newPacks: string[];
  plan: LfsPlan | null;
}

/** What the backend's work on the shown repo found, for repo `id`'s view. */
export type RepoNews = { id: number } & (
  | { kind: "refs"; opened: Opened }
  /** `fresh`: the won't-merge files not told before. */
  | { kind: "overlap"; overlap: Overlap | null; fresh: OverlapFile[] }
  /** `ask`: the download is above the limit and wasn't told before; `offers`: unfollowed scenes open in Unity. */
  | { kind: "follow"; toDownload: Share; ask: boolean; offers: SceneShare[]; fresh: SceneShare[] }
  | { kind: "followed"; followed: Followed }
  | { kind: "followFailed"; error: WireFailure }
  | { kind: "checkingLocks" }
  /** `null`: the server couldn't be asked. */
  | { kind: "locks"; locks: LfsLock[] | null }
);
export type NewsOf<K extends RepoNews["kind"]> = Extract<RepoNews, { kind: K }>;

/** One side of a comparison (R12): a branch, tag, stash, commit id, or the working copy. */
export type ComparePoint = { kind: "rev"; rev: string } | { kind: "worktree" };
/** "brings": B against where A and B split; "snapshot": the two snapshots. */
export type CompareMode = "brings" | "snapshot";

export interface CompareCommit {
  id: string;
  shortId: string;
  subject: string;
  author: string;
  time: number;
}

export interface CommitList {
  /** All commits only on this side, merges left out. */
  count: number;
  /** The newest 500. */
  commits: CompareCommit[];
}

export interface Comparison {
  /** A's commit (HEAD's for the working copy). */
  a: string;
  b: string;
  /** Where A and B split; null when they share no history. */
  base: string | null;
  /** The mode used: snapshot when "brings" can't apply. */
  mode: CompareMode;
  /** The commit the "before" versions come from. */
  from: string;
  onlyA: CommitList;
  onlyB: CommitList;
  files: FileChange[];
}

/** How a file both sides changed will merge (R11). */
export type Risk = "wontMerge" | "mayConflict" | "merges";

export interface OverlapFile {
  /** The asset's path; its `.meta` is folded in. */
  path: string;
  risk: Risk;
  /** The remote branch it changed on, e.g. `origin/PartyGame`. */
  on: string;
  /** `on` is the main branch, not the upstream: a pull won't bring it, a merge will. */
  trunk: boolean;
  /** Newest first. */
  authors: string[];
  commits: number;
  /** Unix seconds. */
  newest: number;
  newestCommit: string;
  /** The working copy has changes to it (else only unpushed commits do). */
  dirty: boolean;
}

/** Lines added and removed in one changed file (`git diff --numstat --ignore-cr-at-eol`). */
export interface FileStat {
  path: string;
  added: number;
  removed: number;
  binary: boolean;
  /** Only line endings changed. */
  eolOnly: boolean;
}

/** Per side; LFS files and conflicts are left out. */
export interface ChangeStats {
  staged: FileStat[];
  unstaged: FileStat[];
}

export interface Overlap {
  /** Remote branches compared with, upstream first. */
  against: string[];
  /** Won't-merge first, then newest first. */
  files: OverlapFile[];
}

export interface WorktreeInfo {
  path: string;
  branch: string | null;
  head: string;
  dirtyCount: number;
  isMain: boolean;
}

export interface RepoRefsExtras {
  unity: UnityInfo | null;
  unityError: string | null;
  branches: Branches | null;
  branchError: string | null;
  stashes: StashEntry[] | null;
  stashError: string | null;
  lfs: LfsInfo | null;
  lfsError: string | null;
  tags: TagInfo[] | null;
  tagsError: string | null;
  stacks: BranchStack[] | null;
  stacksError: string | null;
  worktrees: WorktreeInfo[] | null;
  worktreesError: string | null;
}

export interface RepoStatusExtras {
  changeStats: ChangeStats | null;
  changeStatsError: string | null;
  proposals: Inbox | null;
  proposalsError: string | null;
}

export type WorktreeAction =
  | { kind: "stage"; paths: string[] }
  | { kind: "unstage"; paths: string[] }
  | { kind: "discard"; paths: string[] }
  | { kind: "stageHunk"; path: string; hunk: HunkHeader }
  | { kind: "unstageHunk"; path: string; hunk: HunkHeader }
  | { kind: "discardHunk"; path: string; hunk: HunkHeader }
  | { kind: "stageLines"; path: string; select: LineSelect }
  | { kind: "unstageLines"; path: string; select: LineSelect }
  | { kind: "discardLines"; path: string; select: LineSelect };

export type DiffTarget =
  | { kind: "commit"; commit: string }
  | { kind: "worktree"; side: Side }
  | { kind: "stash"; index: number }
  | { kind: "compare"; from: ComparePoint; to: ComparePoint }
  | { kind: "proposal"; proposalId: string };

export type StatsTarget =
  | { kind: "commit"; commit: string }
  | { kind: "stash"; index: number }
  | { kind: "compare"; from: ComparePoint; to: ComparePoint };

export type RevertTarget =
  | { kind: "undo" }
  | { kind: "redo" }
  | { kind: "to"; entry: number };

export type BranchOp =
  | { kind: "checkout"; branch: string }
  | { kind: "create"; name: string; at?: string | null; checkout: boolean }
  | { kind: "rename"; old: string; new: string }
  | { kind: "delete"; name: string; force: boolean }
  | { kind: "deleteRemote"; remote: string; branch: string }
  | { kind: "setUpstream"; branch: string; upstream: string | null }
  | { kind: "checkoutRemote"; remoteBranch: string; localName: string }
  | { kind: "checkoutOption"; option: CheckoutOption }
  | { kind: "stashAndCheckout"; option: CheckoutOption }
  | { kind: "restack"; topBranch: string; onto: string };

export type StashOp =
  | { kind: "save"; message?: string | null; includeUntracked: boolean }
  | { kind: "files"; message: string | null; paths: string[] }
  | { kind: "apply"; index: number }
  | { kind: "pop"; index: number }
  | { kind: "drop"; index: number };

export type TagOp =
  | { kind: "create"; name: string; target?: string | null; message?: string | null }
  | { kind: "delete"; name: string };

export type RemoteTagOp =
  | { kind: "push"; remote: string; name: string }
  | { kind: "delete"; remote: string; name: string };

export type ProposalOp =
  | { kind: "approve"; proposalId: string; message?: string | null; selectedPaths: string[] }
  | { kind: "reject"; proposalIds: string[]; reason?: string | null }
  | { kind: "remove"; proposalId: string };

export interface UnityRepoSetupApply {
  writeGitignore: boolean;
  writeGitattributes: boolean;
}

export interface RepoCommands {
  git_info: { args: Record<string, never>; result: GitInfo };
  launch_path: { args: Record<string, never>; result: string | null };
  set_text_size: { args: { percent: number }; result: null };
  open_repo: { args: { path: string }; result: Opened };
  close_repo: { args: { id: number }; result: null };
  repo_state: { args: { id: number }; result: RepoState };
  repo_refs_extras: { args: { id: number }; result: RepoRefsExtras };
  repo_status_extras: { args: { id: number; includeStats?: boolean }; result: RepoStatusExtras };
  graph_rows: { args: { id: number; start: number; count: number }; result: Row[] };
  graph_find: { args: { id: number; query: string; inFiles?: boolean }; result: number[] };
  graph_row_of: { args: { id: number; commit: string }; result: number | null };
  commit_detail: { args: { id: number; commit: string }; result: CommitDetail };
  file_diff: { args: { id: number; target: DiffTarget; path: string; ignoreWhitespace?: boolean }; result: FileDiff };
  worktree_mutate: { args: { id: number; action: WorktreeAction }; result: Opened };
  refresh_repo: { args: { id: number }; result: Opened };
  set_repo_shown: { args: { id: number; shown: boolean; lfsPrefetch?: boolean }; result: null };
  set_graph_order: { args: { order: GraphOrder }; result: null };
  revert_op: { args: { id: number; target: RevertTarget }; result: Reverted };
  fetch: { args: { id: number; prune?: boolean }; result: Opened };
  op_log: { args: { id: number }; result: OpEntry[] };
  branch_times: { args: { id: number }; result: Record<string, number> };
  restore_files: { args: { id: number; entry: number }; result: Opened };
  cancel_task: { args: { id: number }; result: boolean };
  pull: { args: { id: number; strategy: PullStrategy; remember?: boolean }; result: PullResult };
  push_info: { args: { id: number; remote?: string | null }; result: PushInfo };
  push: {
    args: {
      id: number;
      remote: string;
      branch: string;
      remoteBranch?: string | null;
      setUpstream: boolean;
      forceWithLease: boolean;
      unlock: string[];
    };
    result: PushResult;
  };
  branch_op: { args: { id: number; op: BranchOp }; result: Opened };
  checkout_options: { args: { id: number; commit: string }; result: CheckoutOption[] };
  commit: { args: { id: number; message: string; amend?: boolean; signoff?: boolean; noVerify?: boolean }; result: Opened };
  head_commit_message: { args: { id: number }; result: string | null };
  reset: { args: { id: number; target: string; mode: ResetMode }; result: Opened };
  stash_detail: { args: { id: number; index: number }; result: CommitDetail };
  stash_op: { args: { id: number; op: StashOp }; result: Opened };
  ignore_path: { args: { id: number; path: string; scope: IgnoreScope }; result: Opened };
  pr_url: { args: { id: number; branch: string }; result: string | null };
  unity_meta_issues: { args: { id: number }; result: MetaIssue[] };
  diff_stats: { args: { id: number; target: StatsTarget }; result: FileStat[] };
  unity_check_open_assets: { args: { id: number; range: string }; result: boolean };
  unity_repo_setup: { args: { id: number; apply?: UnityRepoSetupApply | null }; result: UnityRepoSetupStatus };
  refresh_locks: { args: { id: number }; result: null };
  lfs_set_lock: { args: { id: number; path: string; locked: boolean; force?: boolean }; result: null };
  lfs_locks_in_push: { args: { id: number; remote: string; remoteBranch: string; branch: string }; result: LfsLock[] };
  lfs_fetch_object: { args: { id: number; oid: string; size: number; path?: string | null }; result: boolean };
  refresh_index: { args: { id: number }; result: Opened };
  stale_origin_commits: { args: { id: number; upstream: string }; result: string[] };
  tag_op: { args: { id: number; op: TagOp }; result: Opened };
  remote_tag_op: { args: { id: number; op: RemoteTagOp }; result: null };
  file_history: { args: { id: number; path: string; limit?: number }; result: FileCommit[] };
  blame_file: { args: { id: number; path: string; rev?: string | null }; result: BlameLine[] };
  op_log_maintenance: { args: { id: number; prune: boolean }; result: OpLogStats };
  outside_reflog: { args: { id: number; limit?: number }; result: ReflogEntry[] };
  proposal_op: { args: { id: number; op: ProposalOp }; result: Opened };
  proposal_request_changes: {
    args: { id: number; proposalId: string; comment: string; path?: string | null };
    result: ProposalSummary;
  };
  lfs_partial_plan: { args: { id: number; state: PartialState | null }; result: LfsPlan };
  lfs_partial_apply: { args: { id: number; state: PartialState | null }; result: LfsPlan };
  lfs_partial_update: { args: { id: number; state: PartialState | null; limit: number | null }; result: Followed };
  lfs_follow_scene: { args: { id: number; scene: string }; result: Followed };
  lfs_partial_save_seen: { args: { id: number; seen: string[] }; result: null };
  compare: { args: { id: number; a: ComparePoint; b: ComparePoint; mode: CompareMode }; result: Comparison };
  take_version: { args: { id: number; rev: string; path: string }; result: Opened };
  overlap_main_check: { args: { id: number; set?: boolean }; result: boolean };
  propose_from_worktree: {
    args: { id: number; worktreePath: string; message: string; why?: string | null; agent?: string | null };
    result: ProposalSummary;
  };
}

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
export const commit = (id: number, message: string, options: CommitOptions = {}) =>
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
export const lfsPartialPlan = (id: number, state: PartialState | null) => call("lfs_partial_plan", { id, state });
/** Makes the repo partial with `state`, or whole again with null. */
export const lfsPartialApply = (id: number, state: PartialState | null) => call("lfs_partial_apply", { id, state });
/** Saves `state` (null: the saved one) and downloads what it wants; only adds. Above `limit` bytes it waits. */
export const lfsPartialUpdate = (id: number, state: PartialState | null, limit: number | null) =>
  call("lfs_partial_update", { id, state, limit });
export const lfsFollowScene = (id: number, scene: string) => call("lfs_follow_scene", { id, scene });
export const lfsPartialSaveSeen = (id: number, seen: string[]) => call("lfs_partial_save_seen", { id, seen });
/** Compares two points (R12 compare view). */
export const compare = (id: number, a: ComparePoint, b: ComparePoint, mode: CompareMode) =>
  call("compare", { id, a, b, mode });
export const compareStats = (id: number, from: ComparePoint, to: ComparePoint) =>
  call("diff_stats", { id, target: { kind: "compare", from, to } });
export const compareFileDiff = (id: number, from: ComparePoint, to: ComparePoint, path: string, ignoreWhitespace?: boolean) =>
  call("file_diff", {
    id,
    target: { kind: "compare", from, to },
    path,
    ...(ignoreWhitespace ? { ignoreWhitespace: true } : {}),
  });
export const compareUnityDiff = (id: number, from: ComparePoint, to: ComparePoint, path: string) =>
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
