import { emit } from "@tauri-apps/api/event";
import { afterEach } from "vitest";
import type { Commands, Job, MergeRow, MergeState, Opened, RebaseState, RepoNews, Row, SequencerState, Status } from "$lib/api";
import { jobCenter } from "$lib/jobs/center.svelte";
import { mockCommands } from "$lib/test/ipc";

export const GIT = { path: "C:/git/git.exe", version: "2.56.1", source: "system" as const };

export const mkOpened = (over: Partial<Opened> = {}): Opened => ({
  id: 1,
  root: "C:/work/repo",
  rows: 1,
  graphVersion: 0,
  graphOrder: "date",
  state: null,
  refsMoved: false,
  ...over,
});

export const STATUS: Status = {
  root: "C:/work/repo",
  head: { kind: "branch", name: "main" },
  entries: [{ path: "a.txt", kind: "tracked", index: null, worktree: "modified" }],
};

export const ROW: Row = {
  id: "a".repeat(40),
  shortId: "aaaaaaa",
  subject: "first commit",
  author: "Ada",
  time: 1_700_000_000,
  labels: [{ kind: "branch", name: "main", current: true }],
  wip: false,
  place: "straight",
  parentPlace: "straight",
  after: null,
  faded: false,
  layout: { node: 0, segments: [], overflow: false },
};

export type Handlers = Parameters<typeof mockCommands>[0];

export type Answer<T> = () => T | Promise<T>;

export type News = RepoNews extends infer N ? (N extends RepoNews ? Omit<N, "id"> : never) : never;

/** What the backend's background work tells repo `id`'s view. */
export const tell = (news: News, id = 1) => emit("repo-news", { id, ...news });

/** The parts `repo_state` answers with, overridable one by one. */
export interface StateParts {
  /** Told as soon as the repo is shown. */
  news?: News[];
  repo_status?: Answer<Status>;
  merge_state?: Answer<MergeState | null>;
  rebase_state?: Answer<RebaseState | null>;
  sequencer_state?: Answer<SequencerState | null>;
  unity_info?: Answer<import("$lib/api").UnityInfo>;
  branches?: Answer<import("$lib/api").Branches>;
  stashes?: Answer<import("$lib/api").StashEntry[]>;
  lfs_info?: Answer<import("$lib/api").LfsInfo>;
  tags?: Answer<import("$lib/api").TagInfo[]>;
  branch_stacks?: Answer<import("$lib/api").BranchStack[]>;
  worktrees_list?: Answer<import("$lib/api").WorktreeInfo[]>;
  change_stats?: Answer<import("$lib/api").ChangeStats>;
  proposals_list?: Answer<import("$lib/api").Inbox>;
}

// The job store outlives each page: a job a failed test left running must not leak into the next.
export function resetPageTestState() {
  for (const j of jobCenter.live) {
    jobCenter.upsert({ ...j, state: "done", endedAt: 1 });
  }
  jobCenter.forget();
}

export function setupPageTest() {
  afterEach(resetPageTestState);
}

export function job(over: Partial<Job> & Pick<Job, "id" | "title">): Job {
  return {
    repo: 1,
    root: "C:/work/repo",
    kind: "fetch",
    background: false,
    cancellable: true,
    state: "running",
    waiting: null,
    steps: [],
    progress: null,
    error: null,
    queuedAt: 0,
    startedAt: 0,
    endedAt: null,
    ...over,
  };
}

export function mergeRow(over: Partial<MergeRow> & Pick<MergeRow, "id" | "source">): MergeRow {
  return {
    kind: "value",
    fileId: over.id.split("/")[0],
    objectPath: "Ship / Engine",
    component: "Thruster.cs",
    property: "speed",
    base: null,
    yours: null,
    theirs: null,
    yoursRaw: null,
    theirsRaw: null,
    editable: true,
    yoursDetail: [],
    theirsDetail: [],
    ...over,
  };
}

/** A working app: git found, repos open with ids counting up from 1. */
export function app(extra: Handlers & StateParts = {}) {
  let next = 1;
  const EMPTY_LIB = {
    version: 1,
    folders: [],
    repos: [],
    tabs: { openPaths: [], activePath: null },
    undoAction: null,
    redoAction: null,
  };
  const handlers: Handlers = {
    git_info: () => GIT,
    app_stats: () => ({ cpu: 3, appBytes: 120e6, viewBytes: 290e6, gitBytes: 0 }),
    repo_caches: ({ roots }) => roots.map((root) => ({ root, previewBytes: 0, previewModels: 0, previewTextures: 0, previewGeometry: 0, unityBytes: 0, metaFiles: 0 })),
    launch_path: () => null,
    jobs_list: () => [],
    job_detail: () => null,
    update_check: () => null,
    git_latest: () => ({ version: "2.55.0.windows.2", systemBehind: false }),
    open_repo: ({ path }: Commands["open_repo"]["args"]) => mkOpened({ id: next++, root: path }),
    op_log: () => [],
    graph_rows: () => [ROW],
    close_repo: () => null,
    "plugin:window|set_title": () => null,
    "plugin:window|is_maximized": () => false,
    library_load: () => EMPTY_LIB,
    library_summaries: () => [],
    library_mutate: () => EMPTY_LIB,
    library_save_tabs: () => null,
    library_scan: ({ target }) => ({ root: target.kind === "folder" ? target.root : "C:/Games", totalFound: 0, elapsedMs: 1, groups: [], gone: [] }),
    library_find_repos: () => ({ places: [], repos: [] }),
    clone_repo: ({ dest }) => dest,
    cancel_clone: () => true,
    remote_repos: ({ host }) => ({ host, access: "signedOut", account: null, repos: [] }),
    fetch_many: () => [],
    lfs_partial_save_seen: () => null,
    worktree_mutate: () => mkOpened(),
    config_get_identity: () => ({ userName: "Ada", userEmail: "ada@example.com" }),
    config_set_identity: () => null,
    unity_meta_issues: () => [],
    unity_confirm_verify: () => mkOpened(),
    unity_check_open_assets: () => false,
    set_repo_shown: () => null,
    refresh_locks: () => null,
    lfs_set_lock: () => null,
    lfs_locks_in_push: () => [],
    notify: () => null,
    tag_op: () => mkOpened(),
    remote_tag_op: () => null,
    file_history: () => [],
    blame_file: () => [],
    op_log_maintenance: () => ({ entryCount: 0, totalBytes: 0, prunableCount: 0, reclaimableBytes: 0 }),
    outside_reflog: () => [],
    has_commit_graph: () => false,
    write_commit_graph: () => null,
    unity_diff: () => ({ path: "", addedObjects: 0, removedObjects: 0, modifiedProperties: 0, objects: [] }),
    property_merge_offer: () => ({ kind: "unavailable", reason: "it isn't a Unity YAML file" }),
    property_merge: () => {
      throw "not valid multi-document Unity YAML";
    },
    property_merge_validate: () => ({ unresolved: 0, issues: [] }),
    resolve_conflict: () => mkOpened(),
    unity_post_merge_check: () => [],
    unity_repo_setup: () => ({
      isUnity: false,
      hasGitignore: false,
      gitignoreMissing: [],
      hasGitattributes: false,
      gitattributesMissing: [],
      forceTextOk: false,
      serializationMode: null,
    }),
    file_diff: ({ path }) => ({ path, binary: false, hunks: [] }),
    proposal_op: () => mkOpened(),
    proposal_request_changes: ({ proposalId, comment, path }) => ({
      id: proposalId,
      commitId: "d".repeat(40),
      shortCommit: "ddddddd",
      baseId: "a".repeat(40),
      message: "Proposal",
      why: "",
      agent: "claude-code",
      status: "changesRequested",
      createdAt: 1_700_000_000,
      updatedAt: 1_700_000_000,
      files: [],
      riskFlags: [],
      comments: [{ id: "c-1", author: "Max", text: comment, path: path ?? null, time: 1_700_000_000 }],
      headMoved: false,
    }),
    branch_op: () => mkOpened(),
    lfs_cache: () => ({ objectCount: 0, totalBytes: 0, prunableCount: 0, prunableBytes: 0 }),
    ai_providers: () => ({ cliAvailable: [], configuredEnvKey: false }),
    ai_draft_commit_message: () => "Drafted commit",
    agent_setup: () => "GITGUD_AGENT.md",
    stale_origin_commits: () => [],
    refresh_index: () => mkOpened(),
    repo_config_health: () => ({
      configBytes: 1024,
      staleLfsVerifyEntries: 0,
      bitbucketLfsHost: null,
      bitbucketAccessConfigured: false,
      manyFilesEnabled: false,
      fsmonitorEnabled: false,
      untrackedCacheEnabled: false,
      indexVersion: 2,
    }),
    fix_repo_config: ({ fix }) => {
      const manyFiles = fix.kind === "optimize" ? fix.manyFiles : false;
      const fsmonitor = fix.kind === "optimize" ? fix.fsmonitor : false;
      return {
        configBytes: 1024,
        staleLfsVerifyEntries: 0,
        bitbucketLfsHost: null,
        bitbucketAccessConfigured: false,
        manyFilesEnabled: manyFiles ?? false,
        fsmonitorEnabled: fsmonitor ?? false,
        untrackedCacheEnabled: manyFiles ?? false,
        indexVersion: manyFiles ? 4 : 2,
      };
    },
    recent_timings: () => [],
    propose_from_worktree: ({ worktreePath, message, why, agent }) => ({
      id: "p-wt-1",
      commitId: "e".repeat(40),
      shortCommit: "eeeeeee",
      baseId: "a".repeat(40),
      message,
      why: why ?? `Imported from ${worktreePath}`,
      agent: agent ?? "worktree",
      status: "pending",
      createdAt: 1_700_000_000,
      updatedAt: 1_700_000_000,
      files: ["a.txt"],
      riskFlags: [],
      comments: [],
      headMoved: false,
    }),
  };
  const parts: Required<Omit<StateParts, "news">> = {
    repo_status: () => STATUS,
    merge_state: () => null,
    rebase_state: () => null,
    sequencer_state: () => null,
    unity_info: () => ({
      isUnity: false,
      projectRoot: null,
      editorOpen: false,
      editorVersion: null,
      smartMergeConfigured: false,
      smartMergeToolPath: null,
      detectedEditors: [],
    }),
    branches: () => ({
      local: [{ name: "main", current: true, upstream: null, ahead: 0, behind: 0 }],
      remotes: [],
      fetched: null,
    }),
    stashes: () => [],
    lfs_info: () => ({
      installed: false,
      version: null,
      tracked: false,
      supportsLocks: false,
      locksUnsupportedReason: null,
    }),
    tags: () => [],
    branch_stacks: () => [],
    worktrees_list: () => [],
    change_stats: () => ({ staged: [], unstaged: [] }),
    proposals_list: () => ({ proposals: [], unreadable: [] }),
  };
  const {
    repo_status,
    merge_state,
    rebase_state,
    sequencer_state,
    unity_info,
    branches,
    stashes,
    lfs_info,
    tags,
    branch_stacks,
    worktrees_list,
    change_stats,
    proposals_list,
    news = [],
    ...rest
  } = extra;
  handlers.set_repo_shown = ({ id, shown }) => {
    if (shown) {
      setTimeout(() => news.forEach((n) => void tell(n, id)));
    }
    return null;
  };
  Object.assign(handlers, rest);
  Object.assign(
    parts,
    Object.fromEntries(
      Object.entries({
        repo_status,
        merge_state,
        rebase_state,
        sequencer_state,
        unity_info,
        branches,
        stashes,
        lfs_info,
        tags,
        branch_stacks,
        worktrees_list,
        change_stats,
        proposals_list,
      }).filter(([, h]) => h),
    ),
  );
  const capture = async <T,>(fn: Answer<T>): Promise<{ v: T | null; err: string | null }> => {
    try {
      return { v: await fn(), err: null };
    } catch (e) {
      return { v: null, err: typeof e === "string" ? e : e instanceof Error ? e.message : String(e) };
    }
  };
  handlers.repo_refs_extras ??= async () => {
    const [u, b, st, l, t, sk, w] = await Promise.all([
      capture(parts.unity_info),
      capture(parts.branches),
      capture(parts.stashes),
      capture(parts.lfs_info),
      capture(parts.tags),
      capture(parts.branch_stacks),
      capture(parts.worktrees_list),
    ]);
    return {
      unity: u.v,
      unityError: u.err,
      branches: b.v,
      branchError: b.err,
      stashes: st.v,
      stashError: st.err,
      lfs: l.v,
      lfsError: l.err,
      tags: t.v,
      tagsError: t.err,
      stacks: sk.v,
      stacksError: sk.err,
      worktrees: w.v,
      worktreesError: w.err,
    };
  };
  handlers.repo_status_extras ??= async ({ includeStats }) => {
    const [cs, pr] = await Promise.all([
      includeStats === false ? Promise.resolve({ v: null, err: null }) : capture(parts.change_stats),
      capture(parts.proposals_list),
    ]);
    return {
      changeStats: cs.v,
      changeStatsError: cs.err,
      proposals: pr.v,
      proposalsError: pr.err,
    };
  };
  // repo_state is built from its parts, so a test overrides just the status or the merge.
  handlers.repo_state ??= async (args) => {
    const log = await handlers.op_log!(args);
    const done = log.findIndex((e) => !e.undone);
    const undone = done < 0 ? log : log.slice(0, done);
    return {
      read: 0,
      status: await parts.repo_status(),
      merge: await parts.merge_state(),
      rebase: await parts.rebase_state(),
      sequencer: await parts.sequencer_state(),
      undo: done < 0 ? null : log[done].action,
      redo: undone.at(-1)?.action ?? null,
    };
  };
  return mockCommands(handlers);
}
