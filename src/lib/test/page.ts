import { emit } from "@tauri-apps/api/event";
import type { Commands, LibrarySnapshot, MergeState, RebaseState, RepoNews, Row, SequencerState, Status } from "$lib/api";
import { jobCenter } from "$lib/jobs/center.svelte";
import { commitDetail, endLiveJobs, mkOpened } from "$lib/test/fixtures";
import { mockCommands } from "$lib/test/ipc";
import { SETTINGS } from "$lib/test/settings";
import { vitalsSample } from "$lib/test/vitals";
import { vitalsFeed } from "$lib/vitals/feed.svelte";
// The page loads these on demand: compiled here, they don't count in the time of the test that opens one.
import "$lib/components/compare/CompareView.svelte";
import "$lib/components/repo/RepoConflictPane.svelte";
import "$lib/components/settings/SettingsModal.svelte";

export const GIT = { path: "C:/git/git.exe", version: "2.56.1", source: "system" as const };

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

export const EMPTY_LIB: LibrarySnapshot = {
  version: 1,
  folders: [],
  repos: [],
  tabs: { openPaths: [], activePath: null },
  undoAction: null,
  redoAction: null,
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
  endLiveJobs();
  jobCenter.forget();
  vitalsFeed.forget();
}

/**
 * A working app: git found, repos open with ids counting up from 1. Only reads are answered:
 * a test names each write it expects, so an unexpected one fails it.
 */
export function app(extra: Handlers & StateParts = {}) {
  let next = 1;
  const handlers: Handlers = {
    ...SETTINGS,
    file_stamp: () => "same",
    diff_stats: () => [],
    graph_row_of: () => null,
    commit_detail: ({ commit }) => commitDetail({ id: commit, shortId: commit.slice(0, 7), subject: ROW.subject }),
    preview_rows: () => [ROW],
    plan_preview_end: () => null,
    unity_asset_info: () => ({ binary: false, classId: null, size: 0, objects: 0 }),
    git_info: () => GIT,
    vitals: () => ({ samples: [vitalsSample({ cpu: 3, appBytes: 120e6, viewBytes: 290e6, gitBytes: 0 })], traffic: [] }),
    repo_composition: () => ({ code: [], kinds: [], lfsFiles: 0, missing: 0 }),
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
    library_save_tabs: () => null,
    library_find_repos: () => ({ places: [], repos: [] }),
    remote_repos: ({ host }) => ({ host, access: "signedOut", account: null, repos: [] }),
    lfs_partial_save_seen: () => null,
    config_get_identity: () => ({ userName: "Ada", userEmail: "ada@example.com" }),
    unity_meta_issues: () => [],
    staged_reversions: () => [],
    head_distance: () => ({ ahead: 1, behind: 0 }),
    unity_check_open_assets: () => false,
    set_repo_shown: () => null,
    refresh_locks: () => null,
    lfs_locks_in_push: () => [],
    notify: () => null,
    file_history: () => [],
    blame_file: () => [],
    op_log_maintenance: () => ({ entryCount: 0, totalBytes: 0, prunableCount: 0, reclaimableBytes: 0 }),
    outside_reflog: () => [],
    write_commit_graph: () => null,
    unity_diff: () => ({ path: "", addedObjects: 0, removedObjects: 0, modifiedProperties: 0, objects: [] }),
    property_merge_offer: () => ({ kind: "unavailable", reason: "it isn't a Unity YAML file" }),
    property_merge_validate: () => ({ unresolved: 0, issues: [] }),
    unity_post_merge_check: () => [],
    file_diff: ({ path }) => ({ path, binary: false, hunks: [] }),
    stale_origin_commits: () => [],
    refresh_index: () => mkOpened(),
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
      statusPending: false,
      merge: await parts.merge_state(),
      rebase: await parts.rebase_state(),
      sequencer: await parts.sequencer_state(),
      undo: done < 0 ? null : log[done].action,
      undoDrift: done < 0 ? null : log[done].drift,
      redo: undone.at(-1)?.action ?? null,
    };
  };
  return mockCommands(handlers);
}
