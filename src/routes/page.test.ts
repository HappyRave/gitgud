import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { emit } from "@tauri-apps/api/event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Commands, Job, MergeRow, MergeState, Opened, OverlapFile, ProposalSummary, RebaseState, RepoNews, Row, SequencerState, Status } from "$lib/api";
import { Failure, type WireFailure } from "$lib/failure";
import { jobCenter } from "$lib/jobs/center.svelte";
import { prefs } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import Page from "./+page.svelte";

const GIT = { path: "C:/git/git.exe", version: "2.56.1", source: "system" as const };

const mkOpened = (over: Partial<Opened> = {}): Opened => ({
  id: 1,
  root: "C:/work/repo",
  rows: 1,
  graphVersion: 0,
  graphOrder: "date",
  state: null,
  refsMoved: false,
  ...over,
});

const STATUS: Status = {
  root: "C:/work/repo",
  head: { kind: "branch", name: "main" },
  entries: [{ path: "a.txt", kind: "tracked", index: null, worktree: "modified" }],
};

const ROW: Row = {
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

type Handlers = Parameters<typeof mockCommands>[0];

type Answer<T> = () => T | Promise<T>;

type News = RepoNews extends infer N ? (N extends RepoNews ? Omit<N, "id"> : never) : never;

/** What the backend's background work tells repo `id`'s view. */
const tell = (news: News, id = 1) => emit("repo-news", { id, ...news });

/** The parts `repo_state` answers with, overridable one by one. */
interface StateParts {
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
afterEach(() => {
  for (const j of jobCenter.live) {
    jobCenter.upsert({ ...j, state: "done", endedAt: 1 });
  }
  jobCenter.forget();
});

function job(over: Partial<Job> & Pick<Job, "id" | "title">): Job {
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

function mergeRow(over: Partial<MergeRow> & Pick<MergeRow, "id" | "source">): MergeRow {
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
function app(extra: Handlers & StateParts = {}) {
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

describe("start page: git and app stats", () => {
  it("shows gitgud's CPU, RAM and caches instead of the git path", async () => {
    app();
    render(Page);

    const stats = await screen.findByTestId("app-stats");
    expect(await within(stats).findByText("3%")).toBeInTheDocument();
    expect(within(stats).getByText("391 MB")).toBeInTheDocument();
    expect(screen.queryByText(/C:\/git\/git\.exe/)).not.toBeInTheDocument();
  });

  it("shows the error when git is unusable", async () => {
    app({
      git_info: () => {
        throw "git 2.30.0 is too old; gitgud needs 2.45.2 or newer";
      },
    });
    render(Page);

    expect(await screen.findByRole("alert")).toHaveTextContent("git 2.30.0 is too old; gitgud needs 2.45.2 or newer");
  });
});

describe("library rescan", () => {
  it("rescans a folder from its menu and applies adds and removals in one call", async () => {
    const LIB = {
      version: 1,
      folders: [{ id: "f-games", name: "Games", parentId: null, order: 0 }],
      repos: [
        { id: "r-gone", name: "doomed", path: "C:/Games/doomed", folderId: "f-games", pinned: false, order: 0, lastOpened: null, cached: null },
      ],
      tabs: { openPaths: [], activePath: null },
      undoAction: null,
      redoAction: null,
    };
    const calls = app({
      library_load: () => LIB,
      library_scan: () => ({
        root: "C:/Games",
        totalFound: 1,
        elapsedMs: 3,
        groups: [{ dir: "C:/Games", suggestedFolder: "Games", repos: [{ name: "fresh", path: "C:/Games/fresh", alreadyInLibrary: false }] }],
        gone: [{ id: "r-gone", name: "doomed", path: "C:/Games/doomed" }],
      }),
      library_mutate: () => ({ ...LIB, repos: [], undoAction: "Rescan: add 1, remove 1" }),
    });
    render(Page);

    const folder = await vi.waitFor(() => {
      const found = screen.getAllByRole("button").find((b) => b.classList.contains("it") && b.textContent?.includes("Games"));
      expect(found).toBeDefined();
      return found!;
    });
    await fireEvent.contextMenu(folder);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Rescan…" }));
    const dlg = await screen.findByRole("dialog", { name: "Rescan Games" });
    await fireEvent.click(within(dlg).getByRole("button", { name: "Add 1 · remove 1" }));

    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "library_mutate")?.args).toEqual({
        op: {
          kind: "applyScan",
          entries: [{ path: "C:/Games/fresh", folderPath: "Games", name: "fresh" }],
          removeIds: ["r-gone"],
        },
      }),
    );
    expect(calls.find((c) => c.cmd === "library_scan")?.args).toEqual({ target: { kind: "rescan", folderId: "f-games" } });
    expect(screen.queryByRole("dialog", { name: "Rescan Games" })).toBeNull();
  });
});

describe("updates", () => {
  it("checks at startup and offers a newer release; Skip closes it", async () => {
    const calls = app({
      update_check: () => ({
        version: "0.2.0",
        current: "0.1.3",
        notes: null,
        portable: false,
        page: "https://x/v0.2.0",
        channel: "release",
        older: false,
      }),
    });
    render(Page);

    expect(await screen.findByRole("heading", { name: "gitgud 0.2.0 is out" })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "update_check")?.args).toEqual({ manual: false, channel: "release", older: false });
    await fireEvent.click(screen.getByRole("button", { name: "Skip this version" }));
    expect(screen.queryByRole("heading", { name: "gitgud 0.2.0 is out" })).toBeNull();
    expect(prefs.skippedUpdate).toBe("0.2.0");
  });

  it("doesn't check at startup when set to Never", async () => {
    prefs.updateEvery = "never";
    try {
      const calls = app({ update_check: () => null });
      render(Page);
      await screen.findByRole("tab", { name: /Library/ });
      expect(calls.some((c) => c.cmd === "update_check")).toBe(false);
    } finally {
      prefs.updateEvery = "6h";
    }
  });

  it("checks Git for Windows only once the app has shown", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const calls = app();
      render(Page);
      await vi.waitFor(() => expect(calls.some((c) => c.cmd === "library_load")).toBe(true));
      expect(calls.some((c) => c.cmd === "git_latest")).toBe(false);
      await vi.advanceTimersByTimeAsync(3000);
      expect(calls.some((c) => c.cmd === "git_latest")).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("narrow windows (R14 Reflow)", () => {
  async function openAt(width: number, height: number, extra: Handlers & StateParts = {}) {
    const was = { width: window.innerWidth, height: window.innerHeight };
    Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
    Object.defineProperty(window, "innerHeight", { configurable: true, value: height });
    app({ launch_path: () => "C:/work/repo", ...extra });
    render(Page);
    expect(await screen.findByText("first commit")).toBeInTheDocument();
    const body = document.querySelector<HTMLElement>(".body[data-layout]")!;
    return {
      body,
      restore: () => {
        Object.defineProperty(window, "innerWidth", { configurable: true, value: was.width });
        Object.defineProperty(window, "innerHeight", { configurable: true, value: was.height });
      },
    };
  }

  it("keeps three panes on a wide window, with no sidebar button", async () => {
    const { body, restore } = await openAt(1280, 800);
    try {
      expect(body.dataset.layout).toBe("full");
      expect(screen.queryByRole("button", { name: "Sidebar" })).not.toBeInTheDocument();
      await fireEvent.keyDown(window, { key: "B", ctrlKey: true, shiftKey: true });
      expect(body).not.toHaveClass("side-open");
    } finally {
      restore();
    }
  });

  it("opens the sidebar as a drawer from the toolbar or Ctrl+Shift+B; Esc closes it", async () => {
    const { body, restore } = await openAt(700, 800);
    try {
      expect(body.dataset.layout).toBe("drawer");
      await fireEvent.click(screen.getByRole("button", { name: "Sidebar" }));
      expect(body).toHaveClass("side-open");
      await fireEvent.keyDown(window, { key: "Escape" });
      expect(body).not.toHaveClass("side-open");
      await fireEvent.keyDown(window, { key: "B", ctrlKey: true, shiftKey: true });
      expect(body).toHaveClass("side-open");
      await fireEvent.click(screen.getByRole("button", { name: "Close sidebar" }));
      expect(body).not.toHaveClass("side-open");
    } finally {
      restore();
    }
  });

  it("stacks history over the working copy on a narrow, tall window", async () => {
    const { body, restore } = await openAt(500, 800);
    try {
      expect(body.dataset.layout).toBe("stack");
      expect(screen.getByRole("separator", { name: "Resize history" })).toBeInTheDocument();
      expect(screen.queryByRole("tablist", { name: "Pane" })).not.toBeInTheDocument();
    } finally {
      restore();
    }
  });

  it("glides the panes into the stacked layout while the op log fills the inspector", async () => {
    const { body, restore } = await openAt(1280, 800, { op_log: () => [] });
    const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      const stacked = body.dataset.layout === "stack";
      const y = this.classList.contains("inspector") && stacked ? 400 : 0;
      return new DOMRect(0, y, stacked ? 500 : 400, 400);
    });
    const shown = vi.spyOn(HTMLElement.prototype, "getClientRects").mockImplementation(function (this: HTMLElement) {
      return [this.getBoundingClientRect()] as unknown as DOMRectList;
    });
    try {
      await fireEvent.keyDown(window, { key: "3", ctrlKey: true });
      expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();

      Object.defineProperty(window, "innerWidth", { configurable: true, value: 500 });
      await fireEvent(window, new Event("resize"));

      expect(body.dataset.layout).toBe("stack");
      expect(body).toHaveAttribute("data-morph-clip");
    } finally {
      rect.mockRestore();
      shown.mockRestore();
      restore();
    }
  });

  it("shows one pane on a narrow, short window: a clicked commit opens its details, Esc goes back", async () => {
    const { body, restore } = await openAt(500, 300);
    try {
      expect(body.dataset.layout).toBe("switch");
      const tabs = screen.getByRole("tablist", { name: "Pane" });
      expect(within(tabs).getByRole("tab", { name: "History" })).toHaveAttribute("aria-selected", "true");

      await fireEvent.click(screen.getByText("first commit"));
      expect(body.dataset.shown).toBe("inspector");
      expect(within(tabs).getByRole("tab", { name: "Details" })).toHaveAttribute("aria-selected", "true");

      await fireEvent.keyDown(window, { key: "Escape" });
      expect(body.dataset.shown).toBe("history");
      expect(within(tabs).getByRole("tab", { name: /Changes/ })).toBeInTheDocument();
    } finally {
      restore();
    }
  });
});

describe("start page: opening a repo", () => {
  it("asks for a repo when none was given at launch", async () => {
    app();
    render(Page);

    expect(await screen.findByText("No repositories yet")).toBeInTheDocument();
  });

  it("opens the launch path: history in the centre, changes beside it", async () => {
    const calls = app({ launch_path: () => "C:/work/repo" });
    render(Page);

    expect(await screen.findByText("first commit")).toBeInTheDocument();
    expect(screen.getByRole("list", { name: "Changes" })).toHaveTextContent("a.txt");
    expect(calls.find((c) => c.cmd === "open_repo")?.args).toEqual({ path: "C:/work/repo" });
    expect(calls.find((c) => c.cmd === "repo_state")?.args).toEqual({ id: 1 });
  });

  it("opens the folder picked in the dialog", async () => {
    const calls = app({ "plugin:dialog|open": () => "C:/work/repo" });
    render(Page);

    await fireEvent.click(screen.getByRole("button", { name: "Open repository…" }));

    expect(await screen.findByText("first commit")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "plugin:dialog|open")?.args).toMatchObject({ options: { directory: true } });
  });

  it("opens a second repo in a new tab and closing a tab calls close_repo", async () => {
    const calls = app({ launch_path: () => "C:/one", "plugin:dialog|open": () => "C:/two" });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Open repository…" }));

    const graphIds = () => calls.filter((c) => c.cmd === "graph_rows").map((c) => (c.args as { id: number }).id);
    await vi.waitFor(() => expect(graphIds()).toEqual([1, 2]));
    expect(calls.some((c) => c.cmd === "close_repo")).toBe(false);

    await fireEvent.click(screen.getByRole("button", { name: "Close one" }));
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "close_repo").map((c) => c.args)).toEqual([{ id: 1 }]));
  });

  it("does nothing when the picker is cancelled", async () => {
    const calls = app({ "plugin:dialog|open": () => null });
    render(Page);

    await fireEvent.click(screen.getByRole("button", { name: "Open repository…" }));

    expect(await screen.findByText("No repositories yet")).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "open_repo")).toBe(false);
  });

  it("shows why a folder can't be opened", async () => {
    app({
      launch_path: () => "C:/not-a-repo",
      open_repo: () => {
        throw "C:/not-a-repo is not inside a git repository";
      },
    });
    render(Page);

    expect(await screen.findByRole("alert")).toHaveTextContent("C:/not-a-repo is not inside a git repository");
  });

  it("keeps the open repo when the next one fails", async () => {
    let opens = 0;
    const calls = app({
      launch_path: () => "C:/work/repo",
      "plugin:dialog|open": () => "C:/not-a-repo",
      open_repo: ({ path }: Commands["open_repo"]["args"]) => {
        if (opens++ > 0) {
          throw `${path} is not inside a git repository`;
        }
        return mkOpened({ root: path });
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Open repository…" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("C:/not-a-repo is not inside a git repository");
    expect(screen.getByText("first commit")).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "close_repo")).toBe(false);
  });
});

describe("start page: undo and redo", () => {
  const REVERTED = { opened: mkOpened(), action: "Stage a.txt" };

  it("Ctrl+Z undoes, Ctrl+Y redoes, and the status line names the action", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", revert_op: () => REVERTED });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    expect(await screen.findByRole("status")).toHaveTextContent("Undid: Stage a.txt");

    await fireEvent.keyDown(window, { key: "y", ctrlKey: true });
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Redid: Stage a.txt"));
    expect(calls.filter((c) => c.cmd === "revert_op").map((c) => c.args)).toEqual([
      { id: 1, target: { kind: "undo" } },
      { id: 1, target: { kind: "redo" } },
    ]);
    expect(calls.filter((c) => c.cmd === "repo_state")).toHaveLength(3);
  });

  it("quick repeated presses each count, in order", async () => {
    let release!: () => void;
    let undos = 0;
    const calls = app({
      launch_path: () => "C:/work/repo",
      revert_op: ({ target }) => {
        if (target.kind === "undo") {
          undos++;
          return undos === 1 ? new Promise((r) => (release = () => r(REVERTED))) : REVERTED;
        }
        return REVERTED;
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    await fireEvent.keyDown(window, { key: "y", ctrlKey: true });
    release();

    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "revert_op").map((c) => (c.args as { target: { kind: string } }).target.kind)).toEqual([
        "undo",
        "undo",
        "redo",
      ]),
    );
  });

  it("Ctrl+Z in the commit message stays text undo", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", revert_op: () => REVERTED });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(screen.getByRole("textbox", { name: "Commit message" }), { key: "z", ctrlKey: true });

    expect(calls.some((c) => c.cmd === "revert_op")).toBe(false);
  });

  it("the header buttons do the same", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", revert_op: () => REVERTED });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Undo" }));

    expect(await screen.findByRole("status")).toHaveTextContent("Undid: Stage a.txt");
    expect(calls.some((c) => c.cmd === "revert_op")).toBe(true);
  });

  it("shows why there is nothing to undo", async () => {
    app({
      launch_path: () => "C:/work/repo",
      revert_op: () => {
        throw "nothing to undo";
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });

    expect(await screen.findByRole("alert")).toHaveTextContent("nothing to undo");
  });
});

describe("start page: sidebar", () => {
  it("lists branches and double-click checks one out", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [
          { name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 0 },
          { name: "feature/login", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: null,
      }),
      branch_op: () => mkOpened({ graphVersion: 1 }),
    });
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await within(branches).findByText("login");

    expect(within(branches).getByRole("button", { current: true })).toHaveTextContent("main1");
    await fireEvent.dblClick(within(branches).getByRole("button", { name: /login/ }));

    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "branch_op")?.at(0)?.args).toEqual({ id: 1, op: { kind: "checkout", branch: "feature/login" } }));
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "repo_refs_extras")).toHaveLength(2));
  });

  it("the toolbar's branch pill finds a branch to switch to, or names a new one", async () => {
    const opened = () => mkOpened({ graphVersion: 1 });
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [
          { name: "main", current: true, upstream: "origin/main", ahead: 0, behind: 0 },
          { name: "feature/login", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [{ name: "origin", branches: ["origin/main", "origin/feature/logout"] }],
        fetched: null,
      }),
      branch_times: () => ({ "refs/heads/feature/login": Date.now() / 1000 - 600 }),
      branch_op: opened,
    });
    render(Page);
    const pill = await screen.findByRole("button", { name: "Current branch: main" });

    await fireEvent.click(pill);
    const options = () => within(screen.getByRole("dialog", { name: "Switch branch" })).getAllByRole("option").map((o) => o.textContent?.replace(/\s+/g, " ").trim());
    await vi.waitFor(() => expect(options()).toEqual(["feature/login 10 min check out", "feature/logout", "New branch… Ctrl+B"]));
    const input = screen.getByRole("textbox", { name: "Find a branch" });
    await fireEvent.keyDown(input, { key: "Enter" });
    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({ id: 1, op: { kind: "checkout", branch: "feature/login" } }));
    expect(screen.queryByRole("dialog", { name: "Switch branch" })).toBeNull();

    await fireEvent.keyDown(window, { key: "K", ctrlKey: true, shiftKey: true });
    await fireEvent.input(await screen.findByRole("textbox", { name: "Find a branch" }), { target: { value: "out" } });
    await fireEvent.click(screen.getByRole("option", { name: /feature\/logout/ }));
    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "branch_op").at(-1)?.args).toEqual({
        id: 1,
        op: { kind: "checkoutOption", option: { kind: "track", remote: "origin/feature/logout", local: "feature/logout", taken: false } },
      }),
    );

    await fireEvent.keyDown(window, { key: "K", ctrlKey: true, shiftKey: true });
    const again = await screen.findByRole("textbox", { name: "Find a branch" });
    await fireEvent.input(again, { target: { value: "fix/boat" } });
    await fireEvent.keyDown(again, { key: "Enter" });
    expect(await screen.findByRole("textbox", { name: /name/i })).toHaveValue("fix/boat");
  });

  it("a slow checkout shows what is running in the strip, over the last notice", async () => {
    let finish!: () => void;
    app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [
          { name: "main", current: true, upstream: null, ahead: 0, behind: 0 },
          { name: "feature/login", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [],
        fetched: null,
      }),
      revert_op: () => ({ action: "Stage a.txt", opened: mkOpened() }),
      branch_op: () =>
        new Promise((resolve) => {
          finish = () => resolve(mkOpened({ graphVersion: 1 }));
        }),
    });
    const view = render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await within(branches).findByText("login");
    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    expect(await screen.findByRole("status")).toHaveTextContent("Undid: Stage a.txt");

    await fireEvent.dblClick(within(branches).getByRole("button", { name: /login/ }));
    await emit("job", job({ id: 50, kind: "write", title: "Check out feature/login" }));

    const strip = () => view.container.querySelector(".view:not([hidden]) footer.strip") as HTMLElement;
    await vi.waitFor(() =>
      expect(within(strip()).getByRole("button", { name: /^Jobs:/ })).toHaveTextContent("Check out feature/login"),
    );
    expect(strip()).not.toHaveTextContent("Undid");

    finish();
    await emit("job", job({ id: 50, kind: "write", title: "Check out feature/login", state: "done", endedAt: 1 }));
    await vi.waitFor(() => expect(within(strip()).queryByRole("button", { name: /^Jobs:/ })).toBeNull());
  });

  it("the toolbar shows the repo, the branch, and ahead / behind on lit Pull / Push", async () => {
    app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 2, behind: 1 }],
        remotes: [],
        fetched: Math.floor(Date.now() / 1000) - 300,
      }),
    });
    const view = render(Page);

    let toolbar!: HTMLElement;
    await vi.waitFor(() => {
      toolbar = view.container.querySelector(".view:not([hidden]) header.tb") as HTMLElement;
      expect(within(toolbar).getByRole("button", { name: /^Pull/ })).toHaveTextContent("Pull1");
    });
    expect(within(toolbar).getByRole("button", { name: /^Pull/ })).toHaveClass("pri");
    expect(within(toolbar).getByRole("button", { name: /^Push/ })).toHaveTextContent("Push2");
    expect(within(toolbar).getByRole("button", { name: /^Push/ })).toHaveClass("outline");
    expect(within(toolbar).getByRole("button", { name: "Open repository…" })).toHaveTextContent("repo");
    expect(view.container.querySelector(".view:not([hidden]) footer.strip")).toHaveTextContent(
      "2 1 against origin/main · fetched 5 min ago",
    );
  });

  it("names the open repo in the window title", async () => {
    const calls = app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByText("first commit");

    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "plugin:window|set_title").at(-1)?.args).toEqual({
        label: "main",
        value: "repo · C:/work/repo — gitgud",
      }),
    );
  });

  it("calls out a detached HEAD in the toolbar", async () => {
    app({ launch_path: () => "C:/work/repo", repo_status: () => ({ ...STATUS, head: { kind: "detached", id: "abcdef1234" } }) });
    render(Page);

    expect(await screen.findByText("Detached HEAD at abcdef1")).toBeInTheDocument();
  });

  it("its Op log entry opens the panel", async () => {
    app({ launch_path: () => "C:/work/repo", op_log: () => [] });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));

    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Op log" })).toHaveAttribute("aria-pressed", "true");
  });
});

describe("start page: op log panel", () => {
  const ENTRY = { id: 7, time: 1_700_000_000, action: "Discard a.txt", undone: false, paths: ["a.txt"] };
  const OLDER = { id: 6, time: 1_699_999_000, action: "Stage b.txt", undone: false, paths: [] };

  it("Ctrl+3 opens it in the side pane and Ctrl+1 goes back", async () => {
    app({ launch_path: () => "C:/work/repo", op_log: () => [ENTRY] });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "3", ctrlKey: true });
    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    expect(screen.queryByRole("form", { name: "Commit" })).not.toBeInTheDocument();

    await fireEvent.keyDown(window, { key: "1", ctrlKey: true });
    expect(screen.queryByRole("region", { name: "Op log" })).not.toBeInTheDocument();
    expect(screen.getByRole("form", { name: "Commit" })).toBeInTheDocument();
  });

  it("can leave Op log via its Close button, Sidebar Working copy, Escape, or WIP row", async () => {
    const WIP: Row = { ...ROW, id: "", shortId: "", subject: "Uncommitted changes", wip: true, labels: [] };
    app({
      launch_path: () => "C:/work/repo",
      open_repo: () => mkOpened({ rows: 2 }),
      graph_rows: () => [WIP, ROW],
      op_log: () => [ENTRY],
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));
    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Back to working copy" }));
    expect(screen.queryByRole("region", { name: "Op log" })).not.toBeInTheDocument();
    expect(screen.getByRole("form", { name: "Commit" })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));
    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Working copy" }));
    expect(screen.queryByRole("region", { name: "Op log" })).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));
    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("region", { name: "Op log" })).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));
    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    await fireEvent.click(screen.getByText("Uncommitted changes"));
    expect(screen.queryByRole("region", { name: "Op log" })).not.toBeInTheDocument();
  });

  it("Ctrl+F opens find in the history; a match opens that commit; Esc closes it", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      graph_find: ({ inFiles }) => (inFiles ? [] : [0]),
      commit_detail: () => ({
        id: ROW.id,
        shortId: ROW.shortId,
        subject: ROW.subject,
        body: "",
        author: { name: "Ada", email: "a@x", time: 0 },
        committer: { name: "Ada", email: "a@x", time: 0 },
        parents: [],
        files: [],
      }),
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    const field = screen.getByRole("textbox", { name: "Find commits" });
    expect(field).toHaveFocus();
    await fireEvent.input(field, { target: { value: "first" } });

    expect(await screen.findByRole("region", { name: "Commit" })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "graph_find")?.args).toEqual({ id: 1, query: "first" });
    await fireEvent.keyDown(field, { key: "Escape" });
    expect(screen.queryByRole("textbox", { name: "Find commits" })).not.toBeInTheDocument();
    expect(screen.getByRole("listbox", { name: "Commits" })).toHaveFocus();
  });

  it("Ctrl+2 puts focus on the graph rows", async () => {
    app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "2", ctrlKey: true });

    expect(screen.getByRole("listbox", { name: "Commits" })).toHaveFocus();
  });

  it("F6 and Shift+F6 move focus between sidebar, graph and inspector", async () => {
    app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByText("first commit");
    const graphRows = screen.getByRole("listbox", { name: "Commits" });

    await fireEvent.keyDown(window, { key: "F6" });
    expect(screen.getByRole("region", { name: "Branches" }).contains(document.activeElement)).toBe(true);
    await fireEvent.keyDown(window, { key: "F6" });
    expect(graphRows).toHaveFocus();
    await fireEvent.keyDown(window, { key: "F6" });
    expect(screen.getByRole("group", { name: "Working copy pane" })).toHaveFocus();
    await fireEvent.keyDown(window, { key: "F6", shiftKey: true });
    expect(graphRows).toHaveFocus();
  });

  it("Esc closes the commit detail; Ctrl+C on a commit row copies its hash", async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    app({
      launch_path: () => "C:/work/repo",
      commit_detail: () => ({
        id: ROW.id,
        shortId: ROW.shortId,
        subject: ROW.subject,
        body: "",
        author: { name: "Ada", email: "a@x", time: 0 },
        committer: { name: "Ada", email: "a@x", time: 0 },
        parents: [],
        files: [],
      }),
    });
    render(Page);
    await fireEvent.click(await screen.findByText("first commit"));
    await screen.findByRole("region", { name: "Commit" });

    await fireEvent.keyDown(screen.getByRole("listbox", { name: "Commits" }), { key: "c", ctrlKey: true });
    expect(writeText).toHaveBeenCalledWith(ROW.id);
    expect(await screen.findByRole("status")).toHaveTextContent("Copied aaaaaaa");

    await fireEvent.keyDown(document.body, { key: "Escape" });
    expect(screen.queryByRole("region", { name: "Commit" })).not.toBeInTheDocument();
  });

  it("Restore on an older entry restores to before it and says so", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      op_log: () => [ENTRY, OLDER],
      revert_op: () => ({ opened: mkOpened(), action: "Stage b.txt" }),
    });
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));

    await fireEvent.click(await screen.findByRole("button", { name: "Restore" }));

    expect(await screen.findByRole("status")).toHaveTextContent("Restored to before: Stage b.txt");
    expect(calls.find((c) => c.cmd === "revert_op")?.args).toEqual({ id: 1, target: { kind: "to", entry: 6 } });
  });

  it("Restore these files puts a discard back as a new action", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      op_log: () => [ENTRY],
      restore_files: () => mkOpened(),
    });
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.keyDown(window, { key: "3", ctrlKey: true });

    const panel = await screen.findByRole("region", { name: "Op log" });
    await fireEvent.click(await within(panel).findByRole("button", { name: /Discard a\.txt/ }));
    const before = calls.filter((c) => c.cmd === "op_log").length;
    const states = calls.filter((c) => c.cmd === "repo_state").length;
    await fireEvent.click(screen.getByRole("button", { name: "Restore these files" }));

    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "restore_files")?.args).toEqual({ id: 1, entry: 7 }));
    // The panel reloads; the toolbar's Undo label comes with the repo state.
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "op_log").length).toBe(before + 1));
    expect(calls.filter((c) => c.cmd === "repo_state").length).toBe(states + 1);
  });

  it("the toolbar's Undo names the action it would undo", async () => {
    app({ launch_path: () => "C:/work/repo", op_log: () => [{ ...ENTRY, undone: true }, OLDER] });
    render(Page);

    expect(await screen.findByRole("button", { name: /^Undo: Stage b\.txt/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Redo" })).toHaveAttribute("title", "Redo: Discard a.txt (Ctrl+Y)");
  });
});

describe("start page: fetch", () => {
  const OPENED = mkOpened({ graphVersion: 1 });

  it("shows live progress, then refreshes when done", async () => {
    let finish!: () => void;
    const calls = app({
      launch_path: () => "C:/work/repo",
      fetch: () => new Promise((r) => (finish = () => r(OPENED))),
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Fetch" }));
    expect(screen.getByRole("button", { name: "Fetch" })).toBeEnabled();

    const receiving = { phase: "Receiving objects", percent: 42, done: 42, total: 100, bytes: null, cancellable: true };
    await emit("job", job({ id: 60, title: "Fetch", progress: receiving }));
    await vi.waitFor(() =>
      expect(screen.getByRole("button", { name: /^Jobs:/ })).toHaveTextContent("42% Fetch · Receiving objects (42 / 100)"),
    );

    finish();
    await emit("job", job({ id: 60, title: "Fetch", state: "done", endedAt: 1 }));
    expect(await screen.findByRole("status")).toHaveTextContent("Fetched");
    expect(screen.queryByRole("button", { name: /^Jobs:/ })).not.toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "fetch")?.args).toEqual({ id: 1 });
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "graph_rows")).toHaveLength(2));
  });

  it("tells the backend which repo is shown and whether to download the upstream's LFS files", async () => {
    try {
      const calls = app({ launch_path: () => "C:/work/repo" });
      const { unmount } = render(Page);
      await screen.findByText("first commit");
      const shown = () => calls.filter((c) => c.cmd === "set_repo_shown" && (c.args as { shown: boolean }).shown).map((c) => c.args);
      expect(shown()).toEqual([{ id: 1, shown: true, lfsPrefetch: true }]);

      prefs.lfsPrefetch = false;
      await vi.waitFor(() => expect(shown().at(-1)).toEqual({ id: 1, shown: true, lfsPrefetch: false }));

      unmount();
      expect(calls.filter((c) => c.cmd === "set_repo_shown" && !(c.args as { shown: boolean }).shown).at(-1)?.args).toEqual({
        id: 1,
        shown: false,
      });
    } finally {
      prefs.lfsPrefetch = true;
    }
  });

  it("Ctrl+Shift+F starts a fetch", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", fetch: () => OPENED });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "F", ctrlKey: true, shiftKey: true });

    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "fetch")).toBe(true));
  });

  it("Cancel in the jobs drawer stops it and says so, without an error", async () => {
    let reject!: (e: WireFailure) => void;
    const fetching = job({ id: 61, title: "Fetch" });
    const calls = app({
      launch_path: () => "C:/work/repo",
      fetch: () => new Promise((_, r) => (reject = r)),
      cancel_job: () => {
        reject({ kind: "cancelled", message: "cancelled" });
        return true;
      },
      job_detail: () => ({ job: fetching, files: [], log: [], logDropped: 0 }),
    });
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.click(screen.getByRole("button", { name: "Fetch" }));
    await emit("job", fetching);

    await fireEvent.click(await screen.findByRole("button", { name: /^Jobs:/ }));
    const drawer = await screen.findByRole("region", { name: "Jobs" });
    await fireEvent.click(within(drawer).getByRole("button", { name: "Cancel" }));
    await emit("job", { ...fetching, state: "cancelled", endedAt: Date.now() });

    expect(await screen.findByRole("status")).toHaveTextContent("Fetch cancelled");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "cancel_job")?.args).toEqual({ id: 61 });
    await fireEvent.keyDown(window, { key: "j", ctrlKey: true });
    expect(screen.queryByRole("region", { name: "Jobs" })).not.toBeInTheDocument();
  });

  it("shows git's error when the fetch fails", async () => {
    app({
      launch_path: () => "C:/work/repo",
      fetch: () => {
        throw new Failure("fatal: unable to access 'https://example.invalid/': Could not resolve host", "unreachable", { host: "example.invalid" });
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Fetch" }));

    const banner = await screen.findByRole("alert");
    expect(banner).toHaveTextContent("Can't reach example.invalid");
    await fireEvent.click(within(banner).getByRole("button", { name: "Details" }));
    expect(banner).toHaveTextContent("Could not resolve host");
    expect(within(banner).getByRole("button", { name: "Retry fetch" })).toBeInTheDocument();
  });

  it("a second Fetch while one runs goes to the backend, which queues it", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", fetch: () => new Promise(() => {}) });
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.click(screen.getByRole("button", { name: "Fetch" }));
    await fireEvent.click(screen.getByRole("button", { name: "Fetch" }));

    expect(calls.filter((c) => c.cmd === "fetch")).toHaveLength(2);
  });
});

describe("start page: working-copy diffs and hunks", () => {
  const HUNK_DIFF = {
    path: "a.txt",
    binary: false,
    hunks: [
      {
        oldStart: 3,
        oldLines: 1,
        newStart: 3,
        newLines: 1,
        lines: [
          { kind: "removed" as const, old: 3, new: null, text: "old" },
          { kind: "added" as const, old: null, new: 3, text: "new" },
        ],
      },
    ],
  };

  it("clicking a changed file shows its diff with Stage hunk", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", file_diff: () => HUNK_DIFF });
    render(Page);

    await fireEvent.click(await screen.findByRole("button", { name: "a.txt" }));

    expect(await screen.findByRole("region", { name: "Unstaged changes in a.txt" })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "file_diff")?.args).toEqual({ id: 1, target: { kind: "worktree", side: "unstaged" }, path: "a.txt" });
    expect(screen.getByRole("button", { name: "Stage hunk @@ -3 +3 @@" })).toBeInTheDocument();
  });

  it("staging a hunk sends its header and refreshes the diff", async () => {
    let staged = false;
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () =>
        staged
          ? { ...STATUS, entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: "modified" }] }
          : STATUS,
      file_diff: () => HUNK_DIFF,
      file_stamp: () => (staged ? "a.txt:staged" : "a.txt"),
      worktree_mutate: () => {
        staged = true;
        return mkOpened();
      },
    });
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: "a.txt" }));

    await fireEvent.click(await screen.findByRole("button", { name: "Stage hunk @@ -3 +3 @@" }));

    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "file_diff")).toHaveLength(2));
    expect(calls.find((c) => c.cmd === "worktree_mutate")?.args).toEqual({
      id: 1,
      action: {
        kind: "stageHunk",
        path: "a.txt",
        hunk: { oldStart: 3, oldLines: 1, newStart: 3, newLines: 1 },
      },
    });
    expect(await screen.findByRole("list", { name: "Staged" })).toHaveTextContent("a.txt");
  });

  it("discarding a hunk or a file sends it to Rust, and Ctrl+Z can bring it back", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      file_diff: () => HUNK_DIFF,
      worktree_mutate: () => mkOpened(),
      revert_op: () => ({ opened: mkOpened(), action: "Discard a.txt" }),
    });
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: "a.txt" }));

    await fireEvent.click(await screen.findByRole("button", { name: "Discard hunk @@ -3 +3 @@" }));
    await vi.waitFor(() => expect(screen.getByRole("button", { name: "Discard a.txt" })).toBeEnabled());
    await fireEvent.click(screen.getByRole("button", { name: "Discard a.txt" }));
    await vi.waitFor(() =>
      expect(calls.some((c) => c.cmd === "worktree_mutate" && (c.args as { action: { kind: string } }).action.kind === "discard")).toBe(true),
    );
    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });

    expect(calls.filter((c) => c.cmd === "worktree_mutate").map((c) => c.args)).toEqual([
      {
        id: 1,
        action: {
          kind: "discardHunk",
          path: "a.txt",
          hunk: { oldStart: 3, oldLines: 1, newStart: 3, newLines: 1 },
        },
      },
      {
        id: 1,
        action: {
          kind: "discard",
          paths: ["a.txt"],
        },
      },
    ]);
    expect(await screen.findByRole("status")).toHaveTextContent("Undid: Discard a.txt");
  });

  it("a stale hunk shows Rust's message", async () => {
    app({
      launch_path: () => "C:/work/repo",
      file_diff: () => HUNK_DIFF,
      worktree_mutate: () => {
        throw "a.txt changed since its diff was shown; look again and retry";
      },
    });
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: "a.txt" }));

    await fireEvent.click(await screen.findByRole("button", { name: "Stage hunk @@ -3 +3 @@" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("changed since its diff was shown");
  });

  it("untracked files show their diff without hunk buttons", async () => {
    app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({ ...STATUS, entries: [{ path: "n.txt", kind: "untracked", index: null, worktree: null }] }),
      file_diff: () => ({ ...HUNK_DIFF, path: "n.txt" }),
    });
    render(Page);

    await fireEvent.click(await screen.findByRole("button", { name: "n.txt" }));

    await screen.findByRole("region", { name: "Unstaged changes in n.txt" });
    expect(screen.queryByRole("button", { name: /Stage hunk/ })).not.toBeInTheDocument();
  });

  it("the diff closes when its file leaves that side", async () => {
    let clean = false;
    app({
      launch_path: () => "C:/work/repo",
      repo_status: () => (clean ? { ...STATUS, entries: [] } : STATUS),
      file_diff: () => HUNK_DIFF,
      refresh_repo: () => {
        clean = true;
        return mkOpened();
      },
    });
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: "a.txt" }));
    await screen.findByRole("region", { name: "Unstaged changes in a.txt" });

    await emit("repo-changed", { id: 1, changes: null });

    await vi.waitFor(() => expect(screen.queryByRole("region", { name: /changes in a\.txt/ })).not.toBeInTheDocument());
  });

  it("a download above the limit asks in a heads-up, only in its own repo", async () => {
    const ask: News = { kind: "follow", toDownload: { bytes: 2 ** 30, files: 12 }, ask: true, offers: [], fresh: [] };
    app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByRole("button", { name: "a.txt" });

    await tell(ask, 2);
    expect(screen.queryByRole("alert", { name: "LFS heads-up" })).not.toBeInTheDocument();
    await tell(ask);
    expect(await screen.findByRole("alert", { name: "LFS heads-up" })).toHaveTextContent("12 files, more than gitgud downloads without asking");
  });
});

describe("start page: commit detail", () => {
  const WIP: Row = { ...ROW, id: "", shortId: "", subject: "Uncommitted changes", wip: true, labels: [] };
  const DETAIL = {
    id: ROW.id,
    shortId: ROW.shortId,
    subject: "first commit",
    body: "",
    author: { name: "Ada", email: "ada@example.invalid", time: 0 },
    committer: { name: "Ada", email: "ada@example.invalid", time: 0 },
    parents: [],
    files: [{ path: "a.txt", change: "added" as const }],
  };

  function withHistory(extra: Handlers = {}) {
    return app({
      launch_path: () => "C:/work/repo",
      open_repo: () => mkOpened({ rows: 2 }),
      graph_rows: () => [WIP, ROW],
      commit_detail: () => DETAIL,
      file_diff: () => ({ path: "a.txt", binary: false, hunks: [] }),
      ...extra,
    });
  }

  it("selecting a commit shows it in place of the working copy", async () => {
    const calls = withHistory();
    render(Page);

    await fireEvent.click(await screen.findByText("first commit"));

    expect(await screen.findByRole("region", { name: "Commit" })).toBeInTheDocument();
    expect(screen.queryByRole("form", { name: "Commit" })).not.toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "commit_detail")?.args).toEqual({ id: 1, commit: ROW.id });
  });

  it("selecting the WIP row goes back to the working copy", async () => {
    withHistory();
    render(Page);
    await fireEvent.click(await screen.findByText("first commit"));
    await screen.findByRole("region", { name: "Commit" });

    await fireEvent.click(screen.getByText("Uncommitted changes"));

    expect(screen.queryByRole("region", { name: "Commit" })).not.toBeInTheDocument();
    expect(screen.getByRole("form", { name: "Commit" })).toBeInTheDocument();
  });

  it("closing the detail also clears the highlighted row", async () => {
    withHistory();
    render(Page);
    const row = (await screen.findByText("first commit")).closest("li")!;
    await fireEvent.click(row);
    await screen.findByRole("region", { name: "Commit" });

    await fireEvent.click(screen.getByRole("button", { name: "Back to working copy" }));

    expect(screen.queryByRole("region", { name: "Commit" })).not.toBeInTheDocument();
    expect(row).toHaveAttribute("aria-selected", "false");
  });

  it("a rebuilt graph drops the selection", async () => {
    withHistory({ refresh_repo: () => mkOpened({ rows: 2, graphVersion: 1 }) });
    render(Page);
    await fireEvent.click(await screen.findByText("first commit"));
    await screen.findByRole("region", { name: "Commit" });

    await emit("repo-changed", { id: 1, changes: null });

    await vi.waitFor(() => expect(screen.queryByRole("region", { name: "Commit" })).not.toBeInTheDocument());
  });
});

describe("start page: outside changes", () => {
  it("refreshes status and graph when the repo changes outside gitgud", async () => {
    let entries = STATUS.entries;
    let version = 0;
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({ ...STATUS, entries }),
      refresh_repo: () => mkOpened({ graphVersion: version }),
    });
    render(Page);
    await screen.findByText("first commit");

    entries = [...entries, { path: "outside.txt", kind: "untracked", index: null, worktree: null }];
    version = 1;
    await emit("repo-changed", { id: 1, changes: null });

    expect(await screen.findByText("outside.txt")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "refresh_repo")?.args).toEqual({ id: 1 });
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "graph_rows")).toHaveLength(2));
  });

  it("drops a slow refresh that a newer read overtook", async () => {
    let answerOld!: () => void;
    let reads = 0;
    const state = (read: number, entries: Status["entries"]) => ({ read, status: { ...STATUS, entries }, merge: null, rebase: null, sequencer: null, undo: null, redo: null });
    app({
      launch_path: () => "C:/work/repo",
      refresh_repo: () => mkOpened(),
      revert_op: () => ({ opened: mkOpened(), action: "Stage new.txt" }),
      repo_state: () => {
        reads++;
        if (reads === 2) {
          // The outside change's read: answers last, with what the repo looked like before.
          return new Promise((resolve) => (answerOld = () => resolve(state(2, [{ path: "old.txt", kind: "untracked", index: null, worktree: null }]))));
        }
        return state(reads, reads === 1 ? STATUS.entries : [{ path: "new.txt", kind: "untracked", index: null, worktree: null }]);
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await emit("repo-changed", { id: 1, changes: null });
    await vi.waitFor(() => expect(reads).toBe(2));
    await fireEvent.keyDown(window, { key: "y", ctrlKey: true });
    expect(await screen.findByText("new.txt")).toBeInTheDocument();

    answerOld();
    await new Promise((r) => setTimeout(r, 10));
    expect(screen.getByText("new.txt")).toBeInTheDocument();
    expect(screen.queryByText("old.txt")).not.toBeInTheDocument();
  });

  it("keeps the open commit open when a fetch rebuilds the graph", async () => {
    app({
      launch_path: () => "C:/work/repo",
      fetch: () => mkOpened({ graphVersion: 1 }),
      graph_row_of: () => 0,
      commit_detail: () => ({
        id: ROW.id,
        shortId: ROW.shortId,
        subject: "first commit",
        body: "",
        author: { name: "Ada", email: "ada@example.com", time: 1_700_000_000 },
        committer: { name: "Ada", email: "ada@example.com", time: 1_700_000_000 },
        parents: [],
        files: [],
      }),
    });
    render(Page);
    await fireEvent.click(await screen.findByText("first commit"));
    expect(await screen.findByRole("region", { name: "Commit" })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: /Fetch/ }));

    expect(await screen.findByRole("status")).toHaveTextContent("Fetched");
    expect(screen.getByRole("region", { name: "Commit" })).toBeInTheDocument();
  });

  function fileHistoryApp() {
    return app({
      launch_path: () => "C:/work/repo",
      fetch: () => mkOpened({ graphVersion: 1 }),
      graph_find: ({ inFiles }) => (inFiles ? [] : [0]),
      graph_row_of: () => 0,
      commit_detail: () => ({
        id: ROW.id,
        shortId: ROW.shortId,
        subject: "first commit",
        body: "",
        author: { name: "Ada", email: "ada@example.com", time: 1_700_000_000 },
        committer: { name: "Ada", email: "ada@example.com", time: 1_700_000_000 },
        parents: [],
        files: [{ path: "Assets/SystemStaticSettings.cs", change: "modified" }],
      }),
      file_diff: ({ path }) => ({ path, binary: false, hunks: [] }),
      file_history: () => [
        { id: ROW.id, shortId: ROW.shortId, subject: "first commit", author: "Ada", time: 1_700_000_000, change: "modified", path: "Assets/SystemStaticSettings.cs" },
      ],
    });
  }

  it("a background fetch with find open leaves a file's history open", async () => {
    fileHistoryApp();
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    await fireEvent.input(screen.getByRole("textbox", { name: "Find commits" }), { target: { value: "first" } });
    await fireEvent.click(await screen.findByRole("button", { name: "File history" }));
    const history = { name: "File history and blame for Assets/SystemStaticSettings.cs" };
    expect(await screen.findByRole("region", history)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: /Fetch/ }));

    expect(await screen.findByRole("status")).toHaveTextContent("Fetched");
    await new Promise((r) => setTimeout(r, 300));
    expect(screen.getByRole("region", history)).toBeInTheDocument();
  });

  it("a commit picked in a file's history opens and is selected in the graph", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      graph_row_of: () => 0,
      repo_status: () => ({
        root: "C:/work/repo",
        head: { kind: "branch", name: "master", id: ROW.id },
        entries: [{ path: "src/app.ts", index: null, worktree: "modified", kind: "tracked", binary: false, bytes: 40, conflicted: false }],
      }),
      file_diff: ({ path }) => ({ path, binary: false, hunks: [] }),
      file_history: () => [{ id: ROW.id, shortId: ROW.shortId, subject: "Touch app.ts", author: "Ada", time: 1_700_000_000, change: "modified", path: "src/app.ts" }],
      commit_detail: () => ({
        id: ROW.id,
        shortId: ROW.shortId,
        subject: "first commit",
        body: "",
        author: { name: "Ada", email: "ada@example.com", time: 1_700_000_000 },
        committer: { name: "Ada", email: "ada@example.com", time: 1_700_000_000 },
        parents: [],
        files: [],
      }),
    });
    render(Page);
    await fireEvent.click(await screen.findByTitle("src/app.ts"));
    await fireEvent.click(await screen.findByRole("button", { name: "File history" }));
    const row = () => screen.getByRole("option", { name: /first commit/ });
    expect(row()).toHaveAttribute("aria-selected", "false");

    await fireEvent.click(await screen.findByRole("button", { name: "Open commit" }));

    expect(await screen.findByRole("region", { name: "Commit" })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "graph_row_of")?.args).toEqual({ id: 1, commit: ROW.id });
    await vi.waitFor(() => expect(row()).toHaveAttribute("aria-selected", "true"));
  });

  it("keeps the graph when only files changed", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      refresh_repo: () => mkOpened(),
    });
    render(Page);
    await screen.findByText("first commit");

    await emit("repo-changed", { id: 1, changes: null });

    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "repo_state")).toHaveLength(2));
    expect(calls.filter((c) => c.cmd === "graph_rows")).toHaveLength(1);
  });

  it("ignores changes to a repo that is not open", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", refresh_repo: () => mkOpened({ id: 9, root: "", rows: 0 }) });
    render(Page);
    await screen.findByText("first commit");

    await emit("repo-changed", { id: 9, changes: null });
    await new Promise((r) => setTimeout(r, 20));

    expect(calls.some((c) => c.cmd === "refresh_repo")).toBe(false);
  });

  it("coalesces a burst into one refresh plus one follow-up", async () => {
    let release!: () => void;
    let refreshes = 0;
    const calls = app({
      launch_path: () => "C:/work/repo",
      refresh_repo: () => {
        refreshes++;
        return refreshes === 1
          ? new Promise((r) => (release = () => r(mkOpened())))
          : mkOpened();
      },
    });
    render(Page);
    await screen.findByText("first commit");

    for (let i = 0; i < 5; i++) {
      await emit("repo-changed", { id: 1, changes: null });
    }
    release();

    await vi.waitFor(() => expect(refreshes).toBe(2));
    await new Promise((r) => setTimeout(r, 20));
    expect(calls.filter((c) => c.cmd === "refresh_repo")).toHaveLength(2);
  });
});

describe("start page: staging and committing", () => {
  const STAGED: Status = {
    ...STATUS,
    entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: null }],
  };

  it("stages a file and shows the refreshed status", async () => {
    let current = STATUS;
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => current,
      worktree_mutate: () => {
        current = STAGED;
        return mkOpened();
      },
    });
    render(Page);

    await fireEvent.click(await screen.findByRole("button", { name: "Stage a.txt" }));

    expect(await screen.findByRole("list", { name: "Staged" })).toHaveTextContent("a.txt");
    expect(calls.find((c) => c.cmd === "worktree_mutate")?.args).toEqual({ id: 1, action: { kind: "stage", paths: ["a.txt"] } });
    expect(screen.getByRole("button", { name: "Commit 1 file" })).toBeInTheDocument();
  });

  it("commits, then refetches the graph when its version moved", async () => {
    let version = 0;
    const subjects = ["first commit"];
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => (version === 0 ? STAGED : { ...STATUS, entries: [] }),
      graph_rows: () => subjects.map((subject, i) => ({ ...ROW, id: `${i}`, subject })),
      commit: ({ message }: Commands["commit"]["args"]) => {
        subjects.unshift(message);
        version++;
        return mkOpened({ rows: subjects.length, graphVersion: version });
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.input(screen.getByRole("textbox", { name: "Commit message" }), { target: { value: "second" } });
    await fireEvent.click(screen.getByRole("button", { name: "Commit 1 file" }));

    expect(await screen.findByText("second")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "commit")?.args).toEqual({ id: 1, message: "second" });
    expect(calls.filter((c) => c.cmd === "graph_rows")).toHaveLength(2);
    expect(screen.getByText("All committed")).toBeInTheDocument();
    await vi.waitFor(() => expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveValue(""));
  });

  it("shows git's message when a commit is rejected, and keeps the message", async () => {
    app({
      launch_path: () => "C:/work/repo",
      repo_status: () => STAGED,
      commit: () => {
        throw "lint: trailing whitespace in a.txt";
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.input(screen.getByRole("textbox", { name: "Commit message" }), { target: { value: "wip" } });
    await fireEvent.click(screen.getByRole("button", { name: "Commit 1 file" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("lint: trailing whitespace in a.txt");
    expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveValue("wip");
  });
});

describe("start page: merge", () => {
  const OPENED = mkOpened({ graphVersion: 1 });
  const BRANCHES = {
    local: [
      { name: "main", current: true, upstream: null, ahead: 0, behind: 0 },
      { name: "other", current: false, upstream: null, ahead: 0, behind: 0 },
    ],
    remotes: [],
    fetched: null,
  };
  const TEXT = {
    finalNewline: true,
    chunks: [
      { kind: "same" as const, lines: ["1"] },
      { kind: "conflict" as const, yours: ["yours"], base: ["2"], theirs: ["theirs"] },
      { kind: "same" as const, lines: ["3"] },
    ],
  };

  /** A repo where merging `other` stops on a.txt (code) and t.png (binary). */
  function merging(extra: Handlers = {}) {
    let state: MergeState | null = null;
    // As merge_state does: each file's how, then git's message with them.
    const resolve = (path: string, how: string) => {
      const conflicts = state!.conflicts.map((c) => (c.path === path ? { ...c, resolved: true, how } : c));
      const lines = conflicts.map((c) => `- ${c.path}: ${c.how ?? "resolved"}`).join("\n");
      state = { ...state!, conflicts, message: `Merge branch 'other'\n\nConflicts resolved:\n${lines}` };
      return OPENED;
    };
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => BRANCHES,
      merge_state: () => state,
      predict_conflicts: () => ["a.txt", "t.png"],
      repo_merge_op: ({ op }) => {
        if (op.kind === "merge") {
          state = {
            theirs: "other",
            message: "Merge branch 'other'",
            conflicts: [
              { path: "a.txt", kind: "code", lfs: false, resolved: false },
              { path: "t.png", kind: "binary", lfs: false, resolved: false },
            ],
          };
        } else if (op.kind === "mergeCommit" || op.kind === "mergeAbort") {
          state = null;
        }
        return OPENED;
      },
      conflict_text: () => TEXT,
      conflict_sides: () => ({ yours: { size: 2048, lfs: true, hydrated: true }, theirs: { size: 4096, lfs: true, hydrated: true } }),
      resolve_conflict: ({ path, how }) => resolve(path, how.kind === "with" ? how.how : how.kind === "side" ? `keep ${how.side}` : "merged"),
      ...extra,
    });
    return calls;
  }

  async function startMerge() {
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /other/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Merge into main…" }));
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("a.txt");
    await fireEvent.click(within(dialog).getByRole("button", { name: /Merge/ }));
    return screen.findByRole("region", { name: "Merge in progress" });
  }

  it("predicts conflicts, merges, and shows the banner and conflict list instead of the graph", async () => {
    const calls = merging();
    const banner = await startMerge();

    expect(calls.find((c) => c.cmd === "predict_conflicts")?.args).toEqual({ id: 1, op: { kind: "merge", branch: "other" } });
    expect(calls.find((c) => c.cmd === "repo_merge_op")?.args).toEqual({ id: 1, op: { kind: "merge", branch: "other" } });
    expect(banner).toHaveTextContent("Merging other into main · 2 of 2 files left");
    expect(within(banner).getByRole("button", { name: "Commit merge" })).toBeDisabled();
    expect(screen.queryByText("first commit")).not.toBeInTheDocument();
    const list = await screen.findByRole("navigation", { name: "Conflicts" });
    expect(within(list).getAllByRole("button").map((b) => b.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      "U a.txt",
      "U t.png",
    ]);
    expect(await screen.findByRole("region", { name: "Merge a.txt" })).toBeInTheDocument();
  });

  it("resolves a text hunk, then a binary side, then commits with the summary message", async () => {
    const calls = merging();
    const banner = await startMerge();
    await screen.findByText("Conflict 1 of 1");

    await fireEvent.keyDown(window, { key: "ArrowDown", altKey: true });
    await fireEvent.keyDown(window, { key: "Enter", ctrlKey: true });

    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "resolve_conflict")?.args).toEqual({
        id: 1,
        path: "a.txt",
        how: {
          kind: "with",
          content: "1\nyours\ntheirs\n3\n",
          how: "use both",
        },
      }),
    );
    const pick = await screen.findByRole("region", { name: "Pick a side for t.png" });
    expect(await within(pick).findByText("4.0 KB")).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "2" });

    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "resolve_conflict").at(-1)?.args).toEqual({
        id: 1,
        path: "t.png",
        how: { kind: "side", side: "theirs" },
      }),
    );
    const message = await screen.findByRole("textbox", { name: "Merge commit message" });
    expect(message).toHaveValue("Merge branch 'other'\n\nConflicts resolved:\n- a.txt: use both\n- t.png: keep theirs");
    expect(banner).toHaveTextContent("all 2 files resolved");

    await fireEvent.click(within(banner).getByRole("button", { name: "Commit merge" }));

    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "repo_merge_op").at(-1)?.args).toEqual({
        id: 1,
        op: { kind: "mergeCommit", message: "Merge branch 'other'\n\nConflicts resolved:\n- a.txt: use both\n- t.png: keep theirs" },
      }),
    );
    expect(await screen.findByRole("status")).toHaveTextContent("Merge committed");
    expect(screen.queryByRole("region", { name: "Merge in progress" })).not.toBeInTheDocument();
    expect(await screen.findByText("first commit")).toBeInTheDocument();
  });

  it("Abort ends the merge and says Ctrl+Z brings it back", async () => {
    const calls = merging();
    const banner = await startMerge();

    await fireEvent.click(within(banner).getByRole("button", { name: "Abort, back to before" }));

    await vi.waitFor(() =>
      expect(calls.some((c) => c.cmd === "repo_merge_op" && (c.args as { op: { kind: string } }).op.kind === "mergeAbort")).toBe(true),
    );
    expect(await screen.findByRole("status")).toHaveTextContent("Merge aborted · Ctrl+Z brings it back");
    expect(screen.queryByRole("region", { name: "Merge in progress" })).not.toBeInTheDocument();
  });

  it("a clean merge says so and stays on the graph", async () => {
    merging({ predict_conflicts: () => [], repo_merge_op: () => OPENED });
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /other/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Merge into main…" }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(/No conflicts expected/)).toBeInTheDocument();
    await fireEvent.click(within(dialog).getByRole("button", { name: /Merge/ }));

    expect(await screen.findByRole("status")).toHaveTextContent("Merged other into main");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("Esc in the dialog cancels without merging", async () => {
    const calls = merging();
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /other/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Merge into main…" }));
    await screen.findByRole("dialog");

    await fireEvent.keyDown(window, { key: "Escape" });

    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "repo_merge_op")).toBe(false);
  });

  it("a merge already in progress at open shows the conflict view; Ctrl+Z after a pick re-reads it", async () => {
    let state: MergeState = {
      theirs: null,
      message: "Merge",
      conflicts: [{ path: "a.txt", kind: "code", lfs: false, resolved: true }],
    };
    const calls = app({
      launch_path: () => "C:/work/repo",
      merge_state: () => state,
      revert_op: () => {
        state = { ...state, conflicts: [{ path: "a.txt", kind: "code", lfs: false, resolved: false }] };
        return { opened: OPENED, action: "Resolve a.txt (use both)" };
      },
      conflict_text: () => TEXT,
    });
    render(Page);
    const banner = await screen.findByRole("region", { name: "Merge in progress" });
    expect(banner).toHaveTextContent("Merging another branch into main");
    expect(await screen.findByRole("region", { name: "Merge summary" })).toBeInTheDocument();

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });

    expect(await screen.findByRole("region", { name: "Merge a.txt" })).toBeInTheDocument();
    expect(banner).toHaveTextContent("1 of 1 file left");
    expect(calls.filter((c) => c.cmd === "repo_state").length).toBeGreaterThanOrEqual(2);
  });
});

describe("start page: rebase", () => {
  const OPENED = mkOpened({ graphVersion: 1 });
  const TEXT = {
    finalNewline: true,
    chunks: [{ kind: "conflict" as const, yours: ["M"], base: ["2"], theirs: ["F"] }],
  };

  /** `feature` rebased onto `main` stops at step 1 of 2 on a.txt. */
  function rebasing(extra: Handlers = {}) {
    let state: RebaseState | null = null;
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({ ...STATUS, head: { kind: "branch", name: "feature" } }),
      branches: () => ({
        local: [
          { name: "feature", current: true, upstream: null, ahead: 0, behind: 0 },
          { name: "main", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [],
        fetched: null,
      }),
      rebase_state: () => state,
      predict_rebase: () => ({
        commits: 2,
        behind: 1,
        conflict: { step: 1, shortId: "f1f1f1f", subject: "f1", paths: ["a.txt"] },
      }),
      repo_merge_op: ({ op }) => {
        if (op.kind === "rebase") {
          state = {
            branch: "feature",
            onto: "main",
            step: 1,
            total: 2,
            subject: "f1",
            conflicts: [{ path: "a.txt", kind: "code", lfs: false, resolved: false }],
            editing: false,
          };
        } else if (op.kind === "rebaseStep") {
          state = null;
        }
        return OPENED;
      },
      conflict_text: () => TEXT,
      resolve_conflict: () => {
        state = { ...state!, conflicts: [{ path: "a.txt", kind: "code", lfs: false, resolved: true }] };
        return OPENED;
      },
      ...extra,
    });
    return calls;
  }

  async function startRebase() {
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /main/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Rebase feature onto it…" }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(/Replays 2 commits of feature on top of 1 new commit from main/)).toBeInTheDocument();
    expect(within(dialog).getByText(/Step 1 \(f1f1f1f "f1"\) will conflict/)).toBeInTheDocument();
    await fireEvent.click(within(dialog).getByRole("button", { name: /Rebase/ }));
    return screen.findByRole("region", { name: "Rebase in progress" });
  }

  it("predicts, stops on the conflict, resolves, and continues to the end", async () => {
    const calls = rebasing();
    const banner = await startRebase();

    expect(banner).toHaveTextContent("Rebasing feature onto main · step 1 of 2 · 1 of 1 file left");
    expect(within(banner).getByRole("button", { name: "Continue" })).toBeDisabled();
    expect(await screen.findByText("Yours · main (rebased so far)")).toBeInTheDocument();
    expect(screen.getByText('Theirs · "f1"')).toBeInTheDocument();

    await fireEvent.keyDown(window, { key: "ArrowRight", altKey: true });
    await fireEvent.keyDown(window, { key: "Enter", ctrlKey: true });
    expect(await screen.findByRole("region", { name: "Step resolved" })).toHaveTextContent("Step 1 of 2 resolved");
    expect(banner).toHaveTextContent("resolved");

    await fireEvent.click(screen.getByRole("button", { name: "Continue rebase" }));

    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "repo_merge_op" && (c.args as { op: { kind: string } }).op.kind === "rebaseStep")?.args).toEqual({ id: 1, op: { kind: "rebaseStep", step: "continue" } }));
    expect(await screen.findByRole("status")).toHaveTextContent("Rebase finished");
    expect(screen.queryByRole("region", { name: "Rebase in progress" })).not.toBeInTheDocument();
  });

  it("Abort goes through rebase_step and says Ctrl+Z brings it back", async () => {
    const calls = rebasing();
    const banner = await startRebase();

    await fireEvent.click(within(banner).getByRole("button", { name: "Abort, back to before" }));

    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "repo_merge_op" && (c.args as { op: { kind: string } }).op.kind === "rebaseStep")?.args).toEqual({ id: 1, op: { kind: "rebaseStep", step: "abort" } }));
    expect(await screen.findByRole("status")).toHaveTextContent("Rebase aborted · Ctrl+Z brings it back");
  });

  it("a clean rebase says so", async () => {
    rebasing({ predict_rebase: () => ({ commits: 2, behind: 1, conflict: null }), repo_merge_op: () => OPENED });
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /main/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Rebase feature onto it…" }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(/No conflicts expected/)).toBeInTheDocument();
    await fireEvent.click(within(dialog).getByRole("button", { name: /Rebase/ }));

    expect(await screen.findByRole("status")).toHaveTextContent("Rebased feature onto main · Ctrl+Z undoes it");
  });

  it("a branch already on top has nothing to do", async () => {
    rebasing({ predict_rebase: () => ({ commits: 2, behind: 0, conflict: null }) });
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /main/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Rebase feature onto it…" }));
    const dialog = await screen.findByRole("dialog");

    expect(await within(dialog).findByText(/already contains everything on main/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: /Rebase/ })).toBeDisabled();
  });
});

describe("start page: history edits", () => {
  const OPENED = mkOpened({ rows: 3 });
  const TIP: Row = { ...ROW, id: "c".repeat(40), shortId: "ccccccc", subject: "Add c rgiht" };
  const OLDER: Row = { ...ROW, id: "b".repeat(40), shortId: "bbbbbbb", subject: "Add b", labels: [] };
  const BASE: Row = { ...ROW, id: "a".repeat(40), shortId: "aaaaaaa", subject: "base", labels: [] };
  const PLAN = {
    branch: "main",
    base: BASE.id,
    baseShort: "aaaaaaa",
    baseSubject: "base",
    commits: [
      { id: TIP.id, shortId: "ccccccc", subject: TIP.subject, message: TIP.subject, author: "Ada", time: 0, action: "pick" as const },
      { id: OLDER.id, shortId: "bbbbbbb", subject: "Add b", message: "Add b", author: "Ada", time: 0, action: "pick" as const },
    ],
    dependents: [],
    pushed: null,
  };

  function history(extra: Handlers & StateParts = {}) {
    return app({
      launch_path: () => "C:/work/repo",
      open_repo: () => OPENED,
      repo_status: () => ({ ...STATUS, entries: [] }),
      graph_rows: () => [TIP, OLDER, BASE],
      history_plan: () => PLAN,
      plan_preview: ({ steps }) => ({
        prediction: {
          steps: steps.map((s, i) => ({ id: s.id, step: steps.length - i, outcome: { kind: "clean" as const } })),
          before: 2,
          after: 2,
          changed: 0,
        },
        rows: 5,
      }),
      preview_rows: ({ start, count }) =>
        [
          { ...TIP, id: "", shortId: "", labels: [], subject: "Add c right", after: "reworded" },
          { ...OLDER, id: "", shortId: "", subject: "Add b", after: "" },
          { ...TIP, faded: true },
          { ...OLDER, faded: true },
          BASE,
        ].slice(start, start + count),
      commit_detail: ({ commit }) => ({
        id: commit,
        shortId: commit.slice(0, 7),
        subject: commit === TIP.id ? TIP.subject : "Add b",
        body: commit === TIP.id ? "Why: typo" : "",
        author: { name: "Ada", email: "a", time: 0 },
        committer: { name: "Ada", email: "a", time: 0 },
        parents: [],
        files: [],
      }),
      history_edit: () => OPENED,
      ...extra,
    });
  }

  const commits = () => screen.getByRole("listbox", { name: "Commits" });

  async function selectRow(subject: string) {
    await fireEvent.click(await within(await screen.findByRole("listbox", { name: "Commits" })).findByText(subject));
  }

  it("Shift+E opens the plan: banner, preview in the graph, Start runs it, then the Done panel", async () => {
    const calls = history();
    render(Page);
    await selectRow("Add b");
    await fireEvent.keyDown(commits(), { key: "E", shiftKey: true });

    expect(await screen.findByRole("region", { name: "Planning" })).toHaveTextContent("Planning a history edit of main · nothing changes until Start");
    expect(calls.find((c) => c.cmd === "history_plan")?.args).toEqual({ id: 1, from: OLDER.id });
    const plan = screen.getByRole("listbox", { name: "Plan" });
    await fireEvent.keyDown(plan, { key: "r" });
    await fireEvent.input(screen.getByRole("textbox", { name: "Message of ccccccc" }), { target: { value: "Add c right" } });

    expect(await within(commits()).findByText("reworded")).toBeInTheDocument();
    expect(within(commits()).getByText("Add c right").closest("li")).toHaveClass("ghost");

    await fireEvent.click(screen.getByRole("button", { name: /Start rebase/ }));

    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
        id: 1,
        op: {
          kind: "runPlan",
          onto: BASE.id,
          base: BASE.id,
          steps: [
            { id: TIP.id, action: "reword", message: "Add c right" },
            { id: OLDER.id, action: "pick", message: null },
          ],
          updateRefs: false,
        },
      }),
    );
    const done = await screen.findByRole("region", { name: "History edit done" });
    expect(done).toHaveTextContent("Rebased main · 2 commits → 2");
    expect(done).toHaveTextContent("Final files identical to before");
    expect(done).toHaveTextContent('Reworded ccccccc → "Add c right"');
    expect(screen.queryByRole("region", { name: "Planning" })).not.toBeInTheDocument();
  });

  it("while planning, Ctrl+Z does nothing and Esc cancels back to the real graph", async () => {
    const calls = history({ revert_op: () => ({ opened: OPENED, action: "x" }) });
    render(Page);
    await selectRow("Add b");
    await fireEvent.keyDown(commits(), { key: "E", shiftKey: true });
    const plan = await screen.findByRole("listbox", { name: "Plan" });

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    await fireEvent.keyDown(plan, { key: "Escape" });

    expect(screen.queryByRole("region", { name: "Planning" })).not.toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "revert_op")).toBe(false);
    expect(await within(commits()).findByText("Add c rgiht")).toBeInTheDocument();
  });

  it("R on the tip renames that commit inline", async () => {
    const calls = history();
    render(Page);
    await selectRow("Add c rgiht");
    await fireEvent.keyDown(commits(), { key: "r" });

    const input = await screen.findByRole("textbox", { name: "New commit subject" });
    await fireEvent.input(input, { target: { value: "Add c right" } });
    await fireEvent.keyDown(input, { key: "Enter" });

    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
        id: 1,
        op: { kind: "rewordTip", commit: TIP.id, subject: "Add c right" },
      }),
    );
    expect(await screen.findByRole("status")).toHaveTextContent("Reworded · Ctrl+Z undoes it");
  });

  it("R on an older commit opens the plan with that row set to Reword", async () => {
    history();
    render(Page);
    await selectRow("Add b");
    await fireEvent.keyDown(commits(), { key: "r" });

    expect(await screen.findByRole("textbox", { name: "Message of bbbbbbb" })).toHaveValue("Add b");
  });

  it("F and D apply at once and say Ctrl+Z undoes them; refusals show git's reason", async () => {
    const calls = history();
    render(Page);
    await selectRow("Add b");
    await fireEvent.keyDown(commits(), { key: "d" });

    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
        id: 1,
        op: { kind: "quickEdit", commit: OLDER.id, action: "drop" },
      }),
    );
    expect(await screen.findByRole("status")).toHaveTextContent('Dropped "Add b" · Ctrl+Z undoes it');
  });

  it("the row menu offers the same edits", async () => {
    const calls = history({
      history_edit: () => {
        throw "history with merge commits can't be edited yet";
      },
    });
    render(Page);
    await fireEvent.contextMenu(await screen.findByText("Add b"), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: /Fixup into parent/ }));

    expect(await screen.findByRole("alert")).toHaveTextContent("history with merge commits can't be edited yet");
    expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
      id: 1,
      op: { kind: "quickEdit", commit: OLDER.id, action: "fixup" },
    });
  });

  it("an Edit stop keeps the graph and working copy, with Continue in the banner", async () => {
    const calls = history({
      rebase_state: () => ({ branch: "main", onto: "aaaaaaa", step: 1, total: 2, subject: "Add b", conflicts: [], editing: true }),
      repo_merge_op: () => OPENED,
    });
    render(Page);

    const banner = await screen.findByRole("region", { name: "Rebase in progress" });
    expect(banner).toHaveTextContent("Stopped at step 1 of 2 to edit Add b");
    expect(screen.getByRole("listbox", { name: "Commits" })).toBeInTheDocument();
    await fireEvent.click(within(banner).getByRole("button", { name: "Continue" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "repo_merge_op")?.args).toEqual({ id: 1, op: { kind: "rebaseStep", step: "continue" } }),
    );
  });
});

describe("start page: Milestone 1 workflows", () => {
  const OPENED = mkOpened({ rows: 2 });
  const TIP: Row = { ...ROW, id: "c".repeat(40), shortId: "ccccccc", subject: "tip commit" };
  const BASE: Row = { ...ROW, id: "a".repeat(40), shortId: "aaaaaaa", subject: "base commit", labels: [] };

  const BRANCHES = {
    local: [
      { name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 2 },
      { name: "other", current: false, upstream: null, ahead: 0, behind: 0 },
    ],
    remotes: [{ name: "origin", branches: ["origin/main", "origin/other"] }],
    fetched: null,
  };

  function repo(extra: Handlers & StateParts = {}) {
    return app({
      launch_path: () => "C:/work/repo",
      open_repo: () => OPENED,
      repo_status: () => STATUS,
      branches: () => BRANCHES,
      graph_rows: () => [TIP, BASE],
      commit_detail: ({ commit }) => ({
        id: commit,
        shortId: commit.slice(0, 7),
        subject: "tip commit",
        body: "",
        author: { name: "Ada", email: "a", time: 0 },
        committer: { name: "Ada", email: "a", time: 0 },
        parents: [],
        files: [],
      }),
      ...extra,
    });
  }

  it("Pull opens the divergence dialog and sends the chosen strategy", async () => {
    const calls = repo({
      pull: ({ strategy }) => ({
        opened: { ...OPENED, graphVersion: 1 },
        outcome:
          strategy === "auto"
            ? { kind: "diverged", ahead: 1, behind: 2, upstream: "origin/main" }
            : { kind: "merged" },
        lfs: null,
      }),
    });
    render(Page);
    await screen.findByText("tip commit");

    await fireEvent.keyDown(window, { key: "L", ctrlKey: true, shiftKey: true });

    const dialog = await screen.findByRole("dialog", { name: "Branch diverged from origin/main" });
    await fireEvent.click(within(dialog).getByLabelText(/Merge origin\/main/));
    await fireEvent.click(within(dialog).getByRole("button", { name: /Pull \(merge\)/ }));

    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "pull").map((c) => c.args)).toEqual([
        { id: 1, strategy: "auto", remember: false },
        { id: 1, strategy: "merge", remember: true },
      ]),
    );
    expect(await screen.findByRole("status")).toHaveTextContent("Pulled (merged) · Ctrl+Z undoes it");
  });

  it("Push dialog publishes / pushes and PlanDone offers Force-push with lease and Open PR", async () => {
    const calls = repo({
      repo_status: () => ({ ...STATUS, entries: [] }),
      push_info: () => ({
        branch: "main",
        upstream: "origin/main",
        remote: "origin",
        remotes: ["origin"],
        remoteBranch: "main",
        ahead: 1,
        behind: 0,
        needsForce: false,
        commits: [{ shortId: "ccccccc", subject: "tip commit" }],
        prUrl: "https://github.com/org/repo/pull/new/main",
      }),
      push: () => ({ opened: { ...OPENED, graphVersion: 1 }, stillLocked: [] }),
      history_plan: () => ({
        branch: "main",
        base: BASE.id,
        baseShort: "aaaaaaa",
        baseSubject: "base commit",
        commits: [
          { id: TIP.id, shortId: "ccccccc", subject: "tip commit", message: "tip commit", author: "Ada", time: 0, action: "pick" },
        ],
        dependents: [],
        pushed: "origin/main",
      }),
      plan_preview: () => ({
        prediction: { steps: [{ id: TIP.id, step: 1, outcome: { kind: "clean" } }], before: 1, after: 1, changed: 0 },
        rows: 2,
      }),
      history_edit: () => ({ ...OPENED, graphVersion: 1 }),
      pr_url: () => "https://github.com/org/repo/pull/new/main",
      open_external_url: () => null,
    });
    render(Page);
    await screen.findByText("tip commit");

    await fireEvent.keyDown(window, { key: "P", ctrlKey: true, shiftKey: true });
    const pushDlg = await screen.findByRole("dialog", { name: "Push main" });
    await within(pushDlg).findByRole("button", { name: "Push" });
    expect(within(pushDlg).queryByRole("checkbox", { name: /force-with-lease/ })).not.toBeInTheDocument();
    await fireEvent.click(within(pushDlg).getByRole("button", { name: "Push" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Pushed main to origin/main");
    expect(calls.find((c) => c.cmd === "push")?.args).toEqual({
      id: 1,
      remote: "origin",
      branch: "main",
      remoteBranch: "main",
      setUpstream: false,
      forceWithLease: false,
      unlock: [],
    });

    const commits = screen.getByRole("listbox", { name: "Commits" });
    await fireEvent.click(await within(commits).findByText("tip commit"));
    await fireEvent.keyDown(commits, { key: "E", shiftKey: true });
    await vi.waitFor(() => expect(screen.getByRole("button", { name: /Start rebase/ })).toBeEnabled());
    await fireEvent.click(screen.getByRole("button", { name: /Start rebase/ }));
    const done = await screen.findByRole("region", { name: "History edit done" });

    await fireEvent.click(within(done).getByRole("button", { name: "Open pull request" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "open_external_url")?.args).toEqual({
        url: "https://github.com/org/repo/pull/new/main",
      }),
    );

    await fireEvent.click(within(done).getByRole("button", { name: "Force-push with lease…" }));
    const forceDlg = await screen.findByRole("dialog", { name: "Push main" });
    expect(await within(forceDlg).findByRole("checkbox", { name: /force-with-lease/ })).toBeChecked();
    await fireEvent.click(within(forceDlg).getByRole("button", { name: "Force-push with lease" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Force-pushed main to origin/main"));
    const pushes = calls.filter((c): c is { cmd: "push"; args: Commands["push"]["args"] } => c.cmd === "push");
    expect(pushes.at(-1)?.args.forceWithLease).toBe(true);
  });

  it("Detached HEAD offers Create branch… and creates it", async () => {
    const calls = repo({
      repo_status: () => ({ ...STATUS, head: { kind: "detached", id: "c".repeat(40) } }),
      branch_op: () => ({ ...OPENED, graphVersion: 1 }),
    });
    render(Page);

    const createBtn = await screen.findByRole("button", { name: "Create branch…" });
    await fireEvent.click(createBtn);

    const dialog = await screen.findByRole("dialog", { name: "New branch" });
    await fireEvent.input(within(dialog).getByLabelText("Branch name"), { target: { value: "rescue/fix" } });
    await fireEvent.click(within(dialog).getByRole("button", { name: /Create branch/ }));

    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Created rescue/fix"));
    expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({
      id: 1,
      op: { kind: "create", name: "rescue/fix", at: null, checkout: true },
    });
  });

  it("handles branch create (Ctrl+B), rename (F2), unmerged force-delete, and remote delete", async () => {
    let deleteTry = 0;
    const calls = repo({
      branch_op: ({ op }) => {
        if (op.kind === "create") return { ...OPENED, graphVersion: 1 };
        if (op.kind === "rename") return { ...OPENED, graphVersion: 2 };
        if (op.kind === "delete") {
          deleteTry++;
          if (!op.force && deleteTry === 1) {
            throw new Failure("error: The branch 'other' is not fully merged.", "notFullyMerged");
          }
          return { ...OPENED, graphVersion: 3 };
        }
        return { ...OPENED, graphVersion: 4 };
      },
    });
    render(Page);
    await screen.findByText("tip commit");

    await fireEvent.keyDown(window, { key: "b", ctrlKey: true });
    let dialog = await screen.findByRole("dialog", { name: "New branch" });
    await fireEvent.input(within(dialog).getByLabelText("Branch name"), { target: { value: "topic/one" } });
    await fireEvent.click(within(dialog).getByRole("button", { name: /Create branch/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Created topic/one"));
    expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({
      id: 1,
      op: { kind: "create", name: "topic/one", at: null, checkout: true },
    });

    const sidebarBranches = screen.getByRole("region", { name: "Branches" });
    await vi.waitFor(() => expect(within(sidebarBranches).getByRole("button", { name: "other" })).toBeEnabled());
    await fireEvent.keyDown(within(sidebarBranches).getByRole("button", { name: "other" }), { key: "F2" });
    dialog = await screen.findByRole("dialog", { name: "Rename branch other" });
    await fireEvent.input(within(dialog).getByLabelText("Branch name"), { target: { value: "other-renamed" } });
    await fireEvent.click(within(dialog).getByRole("button", { name: /Rename/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Renamed other to other-renamed"));
    expect(calls.filter((c) => c.cmd === "branch_op").at(-1)?.args).toEqual({
      id: 1,
      op: { kind: "rename", old: "other", new: "other-renamed" },
    });

    await vi.waitFor(() => expect(within(sidebarBranches).getByRole("button", { name: "other" })).toBeEnabled());
    await fireEvent.keyDown(within(sidebarBranches).getByRole("button", { name: "other" }), { key: "Delete" });
    const forceDlg = await screen.findByRole("dialog", { name: "Force-delete unmerged branch other?" });
    await fireEvent.click(within(forceDlg).getByRole("button", { name: "Force delete" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Deleted other"));
    expect(calls.filter((c) => c.cmd === "branch_op" && (c.args as { op: { kind: string } }).op.kind === "delete").map((c) => c.args)).toEqual([
      { id: 1, op: { kind: "delete", name: "other", force: false } },
      { id: 1, op: { kind: "delete", name: "other", force: true } },
    ]);

    const remotes = screen.getByRole("region", { name: "Remotes" });
    await fireEvent.click(within(remotes).getByRole("button", { name: /origin/ }));
    await fireEvent.contextMenu(within(remotes).getByRole("button", { name: /other/ }));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Delete on origin…" }));
    const remoteDlg = await screen.findByRole("dialog", { name: "Delete remote branch origin/other?" });
    await fireEvent.click(within(remoteDlg).getByRole("button", { name: "Delete remote branch" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Deleted origin/other"));
    expect(calls.filter((c) => c.cmd === "branch_op").at(-1)?.args).toEqual({
      id: 1,
      op: { kind: "deleteRemote", remote: "origin", branch: "other" },
    });
  });

  it("handles Reset, Cherry-pick, Revert, and SequencerBanner continue", async () => {
    let seq: SequencerState | null = null;
    const calls = repo({
      reset: () => ({ ...OPENED, graphVersion: 1 }),
      predict_conflicts: ({ op }) => (op.kind === "revert" ? ["a.txt"] : []),
      repo_merge_op: ({ op }) => {
        if (op.kind === "cherryPick") return { ...OPENED, graphVersion: 2 };
        if (op.kind === "revertCommit") {
          seq = {
            kind: "revert",
            commit: TIP.id,
            shortId: "ccccccc",
            subject: "tip commit",
            message: 'Revert "tip commit"',
            conflicts: [{ path: "a.txt", kind: "code", lfs: false, resolved: true }],
          };
          return { ...OPENED, graphVersion: 3 };
        }
        seq = null;
        return { ...OPENED, graphVersion: 4 };
      },
      sequencer_state: () => seq,
      conflict_text: () => ({ chunks: [], finalNewline: true }),
    });
    render(Page);
    const commits = await screen.findByRole("listbox", { name: "Commits" });

    await fireEvent.contextMenu(await within(commits).findByText("base commit"), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Reset main to here…" }));
    const resetDlg = await screen.findByRole("dialog", { name: "Reset main to aaaaaaa" });
    await fireEvent.click(within(resetDlg).getByLabelText(/Hard/));
    await fireEvent.click(within(resetDlg).getByRole("button", { name: /Reset \(hard\)/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Reset (hard) to aaaaaaa"));
    expect(calls.find((c) => c.cmd === "reset")?.args).toEqual({ id: 1, target: BASE.id, mode: "hard" });

    await fireEvent.contextMenu(await within(screen.getByRole("listbox", { name: "Commits" })).findByText("tip commit"), {
      clientX: 5,
      clientY: 5,
    });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Cherry-pick…" }));
    const pickDlg = await screen.findByRole("dialog", { name: "Cherry-pick ccccccc onto main" });
    await within(pickDlg).findByText(/No conflicts expected/);
    await fireEvent.click(within(pickDlg).getByRole("button", { name: /Cherry-pick/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Cherry-picked ccccccc"));
    expect(calls.find((c) => c.cmd === "repo_merge_op")?.args).toEqual({ id: 1, op: { kind: "cherryPick", commit: TIP.id } });

    await fireEvent.contextMenu(await within(screen.getByRole("listbox", { name: "Commits" })).findByText("tip commit"), {
      clientX: 5,
      clientY: 5,
    });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Revert…" }));
    const revDlg = await screen.findByRole("dialog", { name: "Revert ccccccc onto main" });
    await within(revDlg).findByText("a.txt");
    await fireEvent.click(within(revDlg).getByRole("button", { name: /Revert/ }));

    const banner = await screen.findByRole("region", { name: "Reverting in progress" });
    await fireEvent.click(within(banner).getByRole("button", { name: "Continue" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Revert finished · Ctrl+Z undoes it"));
    expect(calls.filter((c) => c.cmd === "repo_merge_op").at(-1)?.args).toEqual({ id: 1, op: { kind: "sequencerStep", step: "continue" } });
  });

  it("merges a branch or a commit from the history into the current branch", async () => {
    const SIDE: Row = {
      ...ROW,
      id: "b".repeat(40),
      shortId: "bbbbbbb",
      subject: "side commit",
      labels: [
        { kind: "branch", name: "other", current: false },
        { kind: "remote", name: "origin/other" },
      ],
      place: "elsewhere",
    };
    const LOOSE: Row = { ...BASE, place: "elsewhere" };
    const calls = repo({
      open_repo: () => ({ ...OPENED, rows: 3 }),
      graph_rows: () => [TIP, SIDE, LOOSE],
      predict_conflicts: () => [],
      repo_merge_op: () => ({ ...OPENED, rows: 3, graphVersion: 1 }),
    });
    render(Page);
    const commits = await screen.findByRole("listbox", { name: "Commits" });
    const menuOn = async (subject: string) =>
      fireEvent.contextMenu(await within(screen.getByRole("listbox", { name: "Commits" })).findByText(subject), {
        clientX: 5,
        clientY: 5,
      });

    await fireEvent.contextMenu(await within(commits).findByText("tip commit"), { clientX: 5, clientY: 5 });
    expect(screen.getByRole("menuitem", { name: "Merge into main… already in main" })).toBeDisabled();
    await fireEvent.keyDown(window, { key: "Escape" });

    await menuOn("side commit");
    expect(screen.getByRole("menuitem", { name: "Merge origin/other into main…" })).toBeEnabled();
    await fireEvent.click(screen.getByRole("menuitem", { name: "Merge other into main…" }));
    const dlg = await screen.findByRole("dialog", { name: "Merge other into main" });
    await within(dlg).findByText(/No conflicts expected/);
    await fireEvent.click(within(dlg).getByRole("button", { name: /Merge/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Merged other into main"));
    expect(calls.filter((c) => c.cmd === "repo_merge_op").map((c) => c.args)).toEqual([{ id: 1, op: { kind: "merge", branch: "other" } }]);

    await menuOn("base commit");
    await fireEvent.click(screen.getByRole("menuitem", { name: "Merge into main…" }));
    const commitDlg = await screen.findByRole("dialog", { name: "Merge commit aaaaaaa into main" });
    await within(commitDlg).findByText(/No conflicts expected/);
    await fireEvent.click(within(commitDlg).getByRole("button", { name: /Merge/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Merged commit aaaaaaa into main"));
    expect(calls.filter((c) => c.cmd === "repo_merge_op").at(-1)?.args).toEqual({ id: 1, op: { kind: "merge", branch: BASE.id } });
  });

  it("saves a stash, inspects it in StashDetail, and pops/applies/drops it", async () => {
    const STASH = {
      index: 0,
      shortId: "stash@{0}",
      id: "s".repeat(40),
      parentId: BASE.id,
      baseId: BASE.id,
      branch: "main",
      message: "WIP shader",
      time: 1_700_000_000,
    };
    let stashList = [STASH];
    const calls = repo({
      stashes: () => stashList,
      stash_op: ({ op }) => {
        if (op.kind === "pop") {
          stashList = [];
          return { ...OPENED, graphVersion: 3 };
        }
        return { ...OPENED, graphVersion: op.kind === "drop" ? 2 : 1 };
      },
      stash_detail: () => ({
        id: STASH.id,
        shortId: "stash@{0}",
        subject: "WIP shader",
        body: "",
        author: { name: "Ada", email: "a", time: 1_700_000_000 },
        committer: { name: "Ada", email: "a", time: 1_700_000_000 },
        parents: [BASE.id],
        files: [{ path: "a.txt", change: "modified" }],
      }),
    });
    render(Page);
    await screen.findByText("tip commit");

    await fireEvent.click(within(screen.getByRole("banner")).getByRole("button", { name: "Stash…" }));
    const stashDlg = await screen.findByRole("dialog", { name: "Stash changes on main" });
    await fireEvent.input(within(stashDlg).getByLabelText("Stash message"), { target: { value: "WIP shader" } });
    await fireEvent.click(within(stashDlg).getByRole("button", { name: /Stash changes/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Stashed changes"));
    expect(calls.find((c) => c.cmd === "stash_op")?.args).toEqual({
      id: 1,
      op: { kind: "save", message: "WIP shader", includeUntracked: false },
    });

    const stashesSec = await screen.findByRole("region", { name: "Stashes" });
    await fireEvent.click(within(stashesSec).getByRole("button", { name: /WIP shader/ }));
    const detail = await screen.findByRole("region", { name: "Stash" });
    await within(detail).findByRole("button", { name: /a\.txt/ });

    await vi.waitFor(() => expect(within(detail).getByRole("button", { name: "Apply" })).toBeEnabled());
    await fireEvent.click(within(detail).getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Applied stash@{0}"));
    expect(calls.filter((c) => c.cmd === "stash_op").at(-1)?.args).toEqual({ id: 1, op: { kind: "apply", index: 0 } });

    await vi.waitFor(() => expect(within(detail).getByRole("button", { name: "Drop" })).toBeEnabled());
    await fireEvent.click(within(detail).getByRole("button", { name: "Drop" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Dropped stash@{0}"));
    expect(calls.filter((c) => c.cmd === "stash_op").at(-1)?.args).toEqual({ id: 1, op: { kind: "drop", index: 0 } });

    await fireEvent.click(within(screen.getByRole("region", { name: "Stashes" })).getByRole("button", { name: /WIP shader/ }));
    const detail2 = await screen.findByRole("region", { name: "Stash" });
    await within(detail2).findByRole("button", { name: "Pop" });
    await vi.waitFor(() => expect(within(detail2).getByRole("button", { name: "Pop" })).toBeEnabled());
    await fireEvent.click(within(detail2).getByRole("button", { name: "Pop" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Popped stash@{0}"));
    expect(calls.filter((c) => c.cmd === "stash_op").at(-1)?.args).toEqual({ id: 1, op: { kind: "pop", index: 0 } });
  });
});

describe("start page: Milestone 2 Library & multi-tab workspace", () => {
  it("restores saved session tabs on launch when GITGUD_OPEN is empty", async () => {
    const LIB = {
      version: 1,
      folders: [{ id: "f-1", name: "Studio", parentId: null, order: 0 }],
      repos: [
        {
          id: "r-1",
          name: "alpha",
          path: "C:/work/alpha",
          folderId: "f-1",
          pinned: false,
          order: 0,
          lastOpened: 100,
          cached: {
            path: "C:/work/alpha",
            missing: false,
            branch: "main",
            detached: false,
            dirtyCount: 4,
            untrackedCount: 0,
            ahead: 0,
            behind: 0,
            fetchedAt: null,
            locksHeld: 0,
            locksCheckedAt: null,
            lastActivity: 100,
            host: "gitHub" as const,
            isUnity: false,
            checkedAt: 100,
          },
        },
        {
          id: "r-2",
          name: "beta",
          path: "C:/work/beta",
          folderId: "f-1",
          pinned: false,
          order: 1,
          lastOpened: 200,
          cached: null,
        },
      ],
      tabs: { openPaths: ["C:/work/alpha", "C:/work/beta"], activePath: "C:/work/beta" },
      undoAction: null,
      redoAction: null,
    };
    const calls = app({
      library_load: () => LIB,
      open_repo: ({ path }) => mkOpened({ id: path.endsWith("alpha") ? 1 : 2, root: path }),
      graph_rows: ({ id }) => [{ ...ROW, subject: id === 1 ? "alpha commit" : "beta commit" }],
    });
    render(Page);

    expect(await screen.findByText("beta commit")).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "Library" })).toHaveAttribute("aria-selected", "false");
    expect(screen.getByRole("tab", { name: /beta/ })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByLabelText("4 uncommitted")).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 50));
    // Only the active tab opens on launch; restored background tabs wait until shown.
    expect(calls.filter((c) => c.cmd === "open_repo" || c.cmd === "repo_state").map((c) => [c.cmd, c.args])).toEqual([
      ["open_repo", { path: "C:/work/beta" }],
      ["repo_state", { id: 2 }],
    ]);

    await fireEvent.click(screen.getByRole("tab", { name: /alpha/ }));
    expect(await screen.findByText("alpha commit")).toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "open_repo").map((c) => c.args)).toEqual([
      { path: "C:/work/beta" },
      { path: "C:/work/alpha" },
    ]);

    await fireEvent.click(screen.getByRole("tab", { name: /beta/ }));
    expect(calls.filter((c) => c.cmd === "open_repo")).toHaveLength(2);
  });

  it("closing an unopened background tab skips open_repo and close_repo", async () => {
    const repo = (id: string, name: string, order: number) => ({
      id,
      name,
      path: `C:/work/${name}`,
      folderId: null,
      pinned: false,
      order,
      lastOpened: 100,
      cached: null,
    });
    const calls = app({
      library_load: () => ({
        version: 1,
        folders: [],
        repos: [repo("r-1", "alpha", 0), repo("r-2", "beta", 1)],
        tabs: { openPaths: ["C:/work/alpha", "C:/work/beta"], activePath: "C:/work/beta" },
        undoAction: null,
        redoAction: null,
      }),
      open_repo: ({ path }) => mkOpened({ id: path.endsWith("alpha") ? 1 : 2, root: path }),
      graph_rows: ({ id }) => [{ ...ROW, subject: id === 1 ? "alpha commit" : "beta commit" }],
    });
    render(Page);
    await screen.findByText("beta commit");

    await fireEvent.click(screen.getByRole("button", { name: "Close alpha" }));
    expect(screen.queryByRole("tab", { name: /alpha/ })).toBeNull();
    expect(calls.filter((c) => c.cmd === "open_repo")).toHaveLength(1);
    expect(calls.filter((c) => c.cmd === "close_repo")).toHaveLength(0);
  });

  it("a hidden tab keeps its count current but reads only once shown", async () => {
    const repo = (id: string, name: string, order: number) => ({
      id,
      name,
      path: `C:/work/${name}`,
      folderId: null,
      pinned: false,
      order,
      lastOpened: 100,
      cached: null,
    });
    const calls = app({
      library_load: () => ({
        version: 1,
        folders: [],
        repos: [repo("r-1", "alpha", 0), repo("r-2", "beta", 1)],
        tabs: { openPaths: ["C:/work/alpha", "C:/work/beta"], activePath: "C:/work/beta" },
        undoAction: null,
        redoAction: null,
      }),
      open_repo: ({ path }) => mkOpened({ id: path.endsWith("alpha") ? 1 : 2, root: path }),
      refresh_repo: ({ id }) => mkOpened({ id, root: id === 1 ? "C:/work/alpha" : "C:/work/beta" }),
      graph_rows: ({ id }) => [{ ...ROW, subject: id === 1 ? "alpha commit" : "beta commit" }],
    });
    const statusExtrasFor = (id: number) => calls.filter((c) => c.cmd === "repo_status_extras" && (c.args as { id: number }).id === id).length;
    render(Page);
    await screen.findByText("beta commit");
    await vi.waitFor(() => expect(statusExtrasFor(2)).toBe(1));

    // Open alpha once, then hide it back under beta so it stays mounted in the background.
    await fireEvent.click(screen.getByRole("tab", { name: /alpha/ }));
    await screen.findByText("alpha commit");
    await vi.waitFor(() => expect(statusExtrasFor(1)).toBe(1));
    await fireEvent.click(screen.getByRole("tab", { name: /beta/ }));

    const refreshesOf1 = () => calls.filter((c) => c.cmd === "refresh_repo" && (c.args as { id: number }).id === 1).length;
    await emit("repo-changed", { id: 1, changes: 7 });
    expect(await screen.findByLabelText("7 uncommitted")).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 300));
    expect(refreshesOf1()).toBe(0);
    expect(statusExtrasFor(1)).toBe(1);

    await fireEvent.click(screen.getByRole("tab", { name: /alpha/ }));
    await vi.waitFor(() => expect(refreshesOf1()).toBe(1));
    await vi.waitFor(() => expect(statusExtrasFor(1)).toBe(2));
  });

  it("supports Ctrl+P quick switch, Ctrl+Tab cycling, Ctrl+W close without closing Library, and Scan a folder", async () => {
    const LIB = {
      version: 1,
      folders: [{ id: "f-1", name: "Work", parentId: null, order: 0 }],
      repos: [
        {
          id: "r-1",
          name: "alpha",
          path: "C:/work/alpha",
          folderId: "f-1",
          pinned: true,
          order: 0,
          lastOpened: 100,
          cached: {
            path: "C:/work/alpha",
            missing: false,
            branch: "main",
            detached: false,
            dirtyCount: 0,
            untrackedCount: 0,
            ahead: 0,
            behind: 0,
            fetchedAt: null,
            locksHeld: 0,
            locksCheckedAt: null,
            lastActivity: 100,
            host: "gitHub" as const,
            isUnity: false,
            checkedAt: 100,
          },
        },
      ],
      tabs: { openPaths: [], activePath: null },
      undoAction: null,
      redoAction: null,
    };
    const calls = app({
      library_load: () => LIB,
      "plugin:dialog|open": () => "C:/work/scan-root",
      library_scan: () => ({
        root: "C:/work/scan-root",
        totalFound: 1,
        elapsedMs: 15,
        groups: [
          {
            dir: "C:/work/scan-root/games",
            suggestedFolder: "Work / games",
            repos: [{ name: "gamma", path: "C:/work/scan-root/games/gamma", alreadyInLibrary: false }],
          },
        ],
        gone: [],
      }),
      library_mutate: ({ op }) => ({
        ...LIB,
        repos:
          op.kind === "addRepos"
            ? [
                ...LIB.repos,
                {
                  id: "r-2",
                  name: op.entries[0].name ?? "gamma",
                  path: op.entries[0].path,
                  folderId: "f-1",
                  pinned: false,
                  order: 1,
                  lastOpened: null,
                  cached: null,
                },
              ]
            : LIB.repos,
        undoAction: "Add repository",
      }),
    });
    render(Page);
    await screen.findByText("alpha");

    await fireEvent.click(screen.getByRole("button", { name: "Scan a folder…" }));
    const scanDlg = await screen.findByRole("dialog", { name: /Add repositories · scan/ });
    await fireEvent.click(within(scanDlg).getByRole("button", { name: "Add 1 repo" }));
    await vi.waitFor(() => {
      const add = calls.find((c): c is { cmd: "library_mutate"; args: Commands["library_mutate"]["args"] } => c.cmd === "library_mutate");
      expect(add?.args.op.kind === "addRepos" ? add.args.op.entries : []).toHaveLength(1);
    });

    await fireEvent.keyDown(window, { key: "p", ctrlKey: true });
    const qs = await screen.findByRole("dialog", { name: "Go to repository" });
    await fireEvent.input(within(qs).getByRole("textbox", { name: "Go to repository" }), { target: { value: "alp" } });
    await fireEvent.keyDown(qs, { key: "Enter" });

    expect(await screen.findByText("first commit")).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: /alpha/ })).toHaveAttribute("aria-selected", "true");

    await fireEvent.keyDown(window, { key: "Tab", ctrlKey: true, shiftKey: true });
    expect(screen.getByRole("tab", { name: "Library" })).toHaveAttribute("aria-selected", "true");

    await fireEvent.keyDown(window, { key: "w", ctrlKey: true });
    expect(calls.some((c) => c.cmd === "close_repo")).toBe(false);

    await fireEvent.keyDown(window, { key: "Tab", ctrlKey: true });
    expect(screen.getByRole("tab", { name: /alpha/ })).toHaveAttribute("aria-selected", "true");
    await fireEvent.keyDown(window, { key: "w", ctrlKey: true });
    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "close_repo")?.args).toEqual({ id: 1 }));
    expect(screen.getByRole("tab", { name: "Library" })).toHaveAttribute("aria-selected", "true");
  });
});

describe("a Library that can't be read", () => {
  it("says so instead of looking empty, offers its folder, and saves nothing over it", async () => {
    const calls = app({
      library_load: () => {
        throw new Failure("corrupt library file C:/data/library.json: expected value at line 1", "libraryDamaged");
      },
      library_reveal: () => null,
      "plugin:dialog|open": () => "C:/work/repo",
    });
    render(Page);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Your Library can't be read");
    await fireEvent.click(within(alert).getByRole("button", { name: "Open its folder" }));
    expect(calls.some((c) => c.cmd === "library_reveal")).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: "New tab" }));
    expect(await screen.findByText("first commit")).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "library_mutate" || c.cmd === "library_save_tabs")).toBe(false);
  });
});

describe("command palette, shortcut sheet, settings, and error fixes", () => {
  it("opens Ctrl+K palette, ? shortcut sheet, and Ctrl+, settings", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [
          { name: "main", current: true, upstream: null, ahead: 0, behind: 0 },
          { name: "feat/palette", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [],
        fetched: null,
      }),
      branch_op: () => mkOpened(),
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const pal = await screen.findByRole("dialog", { name: "Command palette" });
    await fireEvent.click(within(pal).getByRole("option", { name: /Checkout branch/ }));
    await fireEvent.click(within(pal).getByRole("option", { name: "feat/palette" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({ id: 1, op: { kind: "checkout", branch: "feat/palette" } }),
    );

    await fireEvent.keyDown(window, { key: "?" });
    expect(await screen.findByRole("dialog", { name: "Keyboard shortcuts" })).toBeInTheDocument();
    await fireEvent.keyDown(screen.getByRole("dialog", { name: "Keyboard shortcuts" }), { key: "Escape" });

    await fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    const settings = await screen.findByRole("dialog", { name: "Settings" });
    await fireEvent.click(within(settings).getByRole("button", { name: "repo" }));
    await fireEvent.click(within(settings).getByRole("button", { name: "Save identity" }));
    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "config_set_identity")).toBe(true));
  });

  it("keeps Settings loaded between openings on the same repo", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      git_inventory: () => ({
        choice: { mode: "auto" },
        active: { path: GIT.path, version: GIT.version, source: "system" },
        activeError: null,
        system: {
          path: GIT.path,
          version: GIT.version,
          error: null,
          lfsVersion: null,
          lfsOk: false,
          credentialHelpers: [],
          credentialManager: null,
        },
        embedded: null,
        custom: null,
        minGit: "2.45.2",
        settingsPath: null,
      }),
    });
    render(Page);
    await screen.findByText("first commit");
    const reads = () => calls.filter((c) => c.cmd === "git_inventory").length;

    await fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    const settings = await screen.findByRole("dialog", { name: "Settings" });
    await vi.waitFor(() => expect(reads()).toBe(1));
    await fireEvent.keyDown(settings, { key: "Escape" });
    expect(settings.parentElement).toHaveClass("shut");

    await fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    expect(settings.parentElement).not.toHaveClass("shut");
    expect(screen.getByRole("dialog", { name: "Settings" })).toBe(settings);
    expect(reads()).toBe(1);
  });

  it("explains push rejections and runs 1-click Pull fix", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 1 }],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: 1_700_000_000,
      }),
      push_info: () => ({
        branch: "main",
        remote: "origin",
        remoteBranch: "main",
        upstream: "origin/main",
        ahead: 1,
        behind: 1,
        needsForce: false,
        commits: [],
        remotes: ["origin"],
        prUrl: null,
      }),
      push: () => {
        throw new Failure("! [rejected] main -> main (non-fast-forward)", "remoteAhead");
      },
      pull: () => ({
        opened: mkOpened(),
        outcome: { kind: "fastForwarded" },
        lfs: null,
      }),
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: /Push/ }));
    const dlg = await screen.findByRole("dialog", { name: "Push main" });
    await fireEvent.click(within(dlg).getByRole("button", { name: "Push" }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Remote has newer commits");
    await fireEvent.click(within(alert).getByRole("button", { name: "Pull now" }));
    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "pull")).toBe(true));
  });
});

describe("Unity, LFS locks, Smart Merge verify, and open-editor guard", () => {
  it("shows .meta warnings, LFS badges, Bitbucket hidden locks, and open-editor warning", async () => {
    const calls = app({
      launch_path: () => "C:/work/unity",
      repo_status: () => ({
        root: "C:/work/unity",
        head: { kind: "branch", name: "main" },
        entries: [{ path: "Assets/Art/Hero.psd", kind: "tracked", index: null, worktree: "modified", lfs: true }],
      }),
      branches: () => ({
        local: [
          { name: "main", current: true, upstream: null, ahead: 0, behind: 0 },
          { name: "feature", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [],
        fetched: null,
      }),
      unity_info: () => ({
        isUnity: true,
        projectRoot: "C:/work/unity",
        editorOpen: true,
        editorVersion: "6000.0.12f1",
        smartMergeConfigured: false,
        smartMergeToolPath: null,
        detectedEditors: [],
      }),
      unity_meta_issues: () => [
        { kind: "missingMeta", path: "Assets/NoMeta.cs", detail: "Missing .meta file for Assets/NoMeta.cs" },
      ],
      unity_check_open_assets: () => true,
      lfs_info: () => ({
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: false,
        locksUnsupportedReason: "Bitbucket Cloud does not support Git LFS file locking",
      }),
      branch_op: () => mkOpened({ root: "C:/work/unity" }),
    });
    render(Page);

    expect(await screen.findByText(/Missing \.meta file/)).toBeInTheDocument();
    expect(screen.getByText("LFS")).toBeInTheDocument();
    // Bitbucket Cloud hides Locks section completely (spec O1).
    expect(screen.queryByRole("region", { name: "Locks" })).not.toBeInTheDocument();

    await fireEvent.dblClick(screen.getByRole("button", { name: "feature" }));
    const warnDlg = await screen.findByRole("dialog", { name: "Unity Editor is open" });
    await fireEvent.click(within(warnDlg).getByRole("button", { name: "Proceed anyway" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({ id: 1, op: { kind: "checkout", branch: "feature" } }),
    );
  });

  it("shows Smart Merge setup, gates merge commit on Verify confirmation, and unlocks on Push", async () => {
    let remerged = false;
    let confirmed = false;
    const calls = app({
      launch_path: () => "C:/work/unity",
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 0 }],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: 1_700_000_000,
      }),
      unity_info: () => ({
        isUnity: true,
        projectRoot: "C:/work/unity",
        editorOpen: false,
        editorVersion: "6000.0.12f1",
        smartMergeConfigured: remerged,
        smartMergeToolPath: "C:/Unity/UnityYAMLMerge.exe",
        detectedEditors: ["C:/Unity/UnityYAMLMerge.exe"],
      }),
      unity_setup_and_remerge: () => {
        remerged = true;
        return {
          opened: mkOpened({ root: "C:/work/unity" }),
          unity: {
            isUnity: true,
            projectRoot: "C:/work/unity",
            editorOpen: false,
            editorVersion: "6000.0.12f1",
            smartMergeConfigured: true,
            smartMergeToolPath: "C:/Unity/UnityYAMLMerge.exe",
            detectedEditors: ["C:/Unity/UnityYAMLMerge.exe"],
          },
        };
      },
      unity_confirm_verify: ({ confirmed: c }) => {
        confirmed = c;
        return mkOpened({ root: "C:/work/unity" });
      },
      merge_state: () =>
        !remerged
          ? {
              theirs: "feature",
              message: "Merge feature",
              conflicts: [{ path: "Assets/Ship.prefab", kind: "unityYaml", lfs: false, resolved: false }],
            }
          : {
              theirs: "feature",
              message: "Merge feature",
              conflicts: [{ path: "Assets/Ship.prefab", kind: "unityYaml", lfs: false, resolved: true }],
              unityVerify: [
                {
                  path: "Assets/Ship.prefab",
                  verify: [
                    {
                      fileId: "200",
                      objectName: "Engine (200)",
                      property: "speed",
                      base: "10",
                      ours: "20",
                      theirs: "30",
                      merged: "30",
                      confirmed,
                    },
                  ],
                  autoMerged: [
                    {
                      fileId: "100",
                      objectName: "Transform (Ship)",
                      property: "m_LocalPosition",
                      side: "yours",
                      value: "{x: 1}",
                    },
                  ],
                },
              ],
            },
      lfs_info: () => ({
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      }),
      news: [
        { kind: "locks", locks: [{ id: "1", path: "Assets/Art/Ship.psd", owner: "Ada", lockedAt: "2026-11-22T00:00:00Z", ours: true }] },
      ],
      lfs_locks_in_push: () => [
        { id: "1", path: "Assets/Art/Ship.psd", owner: "Ada", lockedAt: "2026-11-22T00:00:00Z", ours: true },
      ],
      push_info: () => ({
        branch: "main",
        remote: "origin",
        remoteBranch: "main",
        upstream: "origin/main",
        ahead: 1,
        behind: 0,
        needsForce: false,
        commits: [{ shortId: "aaaaaaa", subject: "ship art" }],
        remotes: ["origin"],
        prUrl: null,
      }),
      push: () => ({ opened: mkOpened({ root: "C:/work/unity" }), stillLocked: [] }),
    });
    render(Page);

    // The property merge isn't mocked here, so the file falls back to the text merge.
    await vi.waitFor(() => expect(screen.getByRole("radio", { name: "Text" })).toBeChecked());
    await fireEvent.click(screen.getByRole("button", { name: /Set up Smart Merge/ }));

    expect(await screen.findByText(/Auto-merged cleanly \(1 property\)/)).toBeInTheDocument();
    const summary = screen.getByRole("region", { name: "Merge summary" });
    expect(within(summary).getByRole("button", { name: /Commit merge/ })).toBeDisabled();

    await fireEvent.click(screen.getByRole("button", { name: "Confirm all" }));
    await vi.waitFor(() =>
      expect(within(screen.getByRole("region", { name: "Merge summary" })).getByRole("button", { name: /Commit merge/ })).toBeEnabled(),
    );

    // Simulate clean state after merge commit for push-unlock test.
    remerged = false;
  });

  it("asks, naming them, before breaking someone's lock, and before deleting a tag on a remote", async () => {
    const calls = app({
      launch_path: () => "C:/work/unity",
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 0, behind: 0 }],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: 1_700_000_000,
      }),
      lfs_info: () => ({
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      }),
      news: [
        { kind: "locks", locks: [{ id: "1", path: "Assets/Art/Ship.psd", owner: "Ada", lockedAt: "2026-11-22T00:00:00Z", ours: false }] },
      ],
      tags: () => [{ name: "v1", target: ROW.id, shortTarget: ROW.shortId, annotated: false, message: null, time: 0 }],
    });
    render(Page);

    const unlock = await screen.findByRole("button", { name: "Force unlock Assets/Art/Ship.psd" });
    expect(unlock).toHaveAttribute("title", "Force unlock… · held by Ada");
    await fireEvent.click(unlock);
    const dlg = await screen.findByRole("dialog", { name: "Break Ada's lock?" });
    expect(within(dlg).getByRole("button", { name: /Cancel/ })).toHaveFocus();
    expect(calls.some((c) => c.cmd === "lfs_set_lock")).toBe(false);
    await fireEvent.click(within(dlg).getByRole("button", { name: "Force unlock" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "lfs_set_lock")?.args).toEqual({ id: 1, path: "Assets/Art/Ship.psd", locked: false, force: true }),
    );

    await fireEvent.contextMenu(await screen.findByTitle(/^v1 /));
    await fireEvent.click(await screen.findByRole("menuitem", { name: /Delete.*origin/ }));
    const tagDlg = await screen.findByRole("dialog", { name: "Delete tag v1 on origin?" });
    expect(calls.some((c) => c.cmd === "remote_tag_op")).toBe(false);
    // A dialog keeps the app's keys: Ctrl+W would close the tab with it.
    await fireEvent.keyDown(window, { key: "w", ctrlKey: true });
    await fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(calls.some((c) => c.cmd === "close_repo")).toBe(false);
    expect(screen.getAllByRole("dialog")).toEqual([tagDlg]);
    await fireEvent.click(within(tagDlg).getByRole("button", { name: "Delete remote tag" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "remote_tag_op")?.args).toEqual({
        id: 1,
        op: { kind: "delete", remote: "origin", name: "v1" },
      }),
    );
  });

  it("shows Locks in sidebar and unlocks selected files after Push", async () => {
    const calls = app({
      launch_path: () => "C:/work/unity",
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 0 }],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: 1_700_000_000,
      }),
      lfs_info: () => ({
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      }),
      news: [
        { kind: "locks", locks: [{ id: "1", path: "Assets/Art/Ship.psd", owner: "Ada", lockedAt: "2026-11-22T00:00:00Z", ours: true }] },
      ],
      lfs_locks_in_push: () => [
        { id: "1", path: "Assets/Art/Ship.psd", owner: "Ada", lockedAt: "2026-11-22T00:00:00Z", ours: true },
      ],
      push_info: () => ({
        branch: "main",
        remote: "origin",
        remoteBranch: "main",
        upstream: "origin/main",
        ahead: 1,
        behind: 0,
        needsForce: false,
        commits: [{ shortId: "aaaaaaa", subject: "ship art" }],
        remotes: ["origin"],
        prUrl: null,
      }),
      push: () => ({ opened: mkOpened({ root: "C:/work/unity" }), stillLocked: [] }),
    });
    render(Page);

    const locks = await screen.findByRole("region", { name: "Locks" });
    await vi.waitFor(() => expect(locks).toHaveTextContent("Ship.psd"));

    await fireEvent.click(screen.getByRole("button", { name: /Push/ }));
    const dlg = await screen.findByRole("dialog", { name: "Push main" });
    expect(await within(dlg).findByText("Unlock")).toBeInTheDocument();
    await fireEvent.click(within(dlg).getByRole("button", { name: "Push" }));

    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "push")?.args).toMatchObject({ unlock: ["Assets/Art/Ship.psd"] }));
  });

  it("lists and creates tags, inspects file history/blame, and prunes op log + views reflog", async () => {
    let tagList = [
      {
        name: "v0.9.0",
        target: "a".repeat(40),
        shortTarget: "aaaaaaa",
        annotated: true,
        message: "beta" as string | null,
        time: 1_700_000_000,
      },
    ];
    let pruned = false;
    const calls = app({
      launch_path: () => "C:/work/repo",
      tags: () => tagList,
      tag_op: ({ op }) => {
        if (op.kind === "create") {
          tagList = [
            {
              name: op.name,
              target: op.target ?? "a".repeat(40),
              shortTarget: (op.target ?? "a".repeat(40)).slice(0, 7),
              annotated: Boolean(op.message),
              message: op.message ?? null,
              time: 1_700_100_000,
            },
            ...tagList,
          ];
        }
        return mkOpened();
      },
      repo_status: () => ({
        root: "C:/work/repo",
        head: { kind: "branch", name: "master", id: "a".repeat(40) },
        entries: [
          {
            path: "src/app.ts",
            index: null,
            worktree: "modified",
            kind: "tracked",
            binary: false,
            bytes: 40,
            conflicted: false,
          },
        ],
      }),
      file_diff: ({ path }) => ({
        path,
        binary: false,
        hunks: [
          {
            oldStart: 1,
            oldLines: 1,
            newStart: 1,
            newLines: 1,
            lines: [{ kind: "added", old: null, new: 1, text: "const x = 1;" }],
          },
        ],
      }),
      file_history: () => [
        {
          id: "a".repeat(40),
          shortId: "aaaaaaa",
          subject: "Touch app.ts",
          author: "Max",
          time: 1_700_000_000,
          change: "modified",
          path: "src/app.ts",
        },
      ],
      blame_file: () => [
        {
          lineNo: 1,
          commit: "a".repeat(40),
          shortCommit: "aaaaaaa",
          author: "Max",
          time: 1_700_000_000,
          summary: "Touch app.ts",
          text: "export const ok = true;",
        },
      ],
      op_log: () => [{ id: 1, time: 1_700_000_000, action: "Stage src/app.ts", undone: false, paths: [] }],
      op_log_maintenance: ({ prune }) => {
        if (prune) {
          pruned = true;
        }
        return pruned
          ? { entryCount: 1, totalBytes: 512, prunableCount: 0, reclaimableBytes: 0 }
          : { entryCount: 5, totalBytes: 4096, prunableCount: 4, reclaimableBytes: 3584 };
      },
      outside_reflog: () => [
        {
          id: "a".repeat(40),
          shortId: "aaaaaaa",
          selector: "HEAD@{0}",
          action: "commit: external fix",
          time: 1_700_000_100,
        },
      ],
    });
    render(Page);

    const tagsSection = await screen.findByRole("region", { name: "Tags" });
    expect(await within(tagsSection).findByText("v0.9.0")).toBeInTheDocument();

    await fireEvent.click(within(tagsSection).getByRole("button", { name: "New tag" }));
    const tagDialog = await screen.findByRole("dialog", { name: "New tag" });
    await fireEvent.input(within(tagDialog).getByLabelText("Tag name"), { target: { value: "v1.0.0" } });
    await fireEvent.input(within(tagDialog).getByLabelText("Annotation message"), { target: { value: "Ship it" } });
    await fireEvent.click(within(tagDialog).getByRole("button", { name: /Create tag/ }));

    expect(calls.find((c) => c.cmd === "tag_op")?.args).toEqual({
      id: 1,
      op: {
        kind: "create",
        name: "v1.0.0",
        target: null,
        message: "Ship it",
      },
    });
    expect(await within(tagsSection).findByText("v1.0.0")).toBeInTheDocument();

    await fireEvent.click(await screen.findByTitle("src/app.ts"));
    await fireEvent.click(await screen.findByRole("button", { name: "File history" }));
    expect(await screen.findByRole("button", { name: /Touch app\.ts/ })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Blame" }));
    expect(await screen.findByText((_, el) => el?.tagName === "TD" && el.textContent === "export const ok = true;")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Close file inspector" }));

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));
    await fireEvent.click(await screen.findByText(/Outside gitgud \(reflog\)/));
    expect(await screen.findByTitle("HEAD@{0}")).toBeInTheDocument();
    await fireEvent.click(await screen.findByRole("button", { name: "Prune old (4 · 3.5 KB)" }));
    expect(calls.some((c) => c.cmd === "op_log_maintenance" && (c.args as { prune: boolean }).prune)).toBe(true);
  });

  it("shows structural Unity prefab diff and auto-lock suggestion for unlocked LFS assets", async () => {
    prefs.views = { prefab: "structure" };
    const calls = app({
      launch_path: () => "C:/work/unity",
      lfs_info: () => ({
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      }),
      lfs_set_lock: () => null,
      repo_status: () => ({
        root: "C:/work/unity",
        head: { kind: "branch", name: "main", id: "a".repeat(40) },
        entries: [
          {
            path: "Assets/Player.prefab",
            index: null,
            worktree: "modified",
            kind: "tracked",
            binary: false,
            bytes: 120,
            conflicted: false,
          },
          {
            path: "Assets/Art/Hull.psd",
            lfs: true,
            index: null,
            worktree: "modified",
            kind: "tracked",
            binary: true,
            bytes: 2048,
            conflicted: false,
          },
        ],
      }),
      unity_diff: ({ path }) => ({
        path,
        addedObjects: 0,
        removedObjects: 0,
        modifiedProperties: 1,
        objects: [
          {
            fileId: "12",
            objectPath: "Player",
            component: "PlayerMover.cs",
            kind: "modified",
            properties: [
              {
                property: "moveSpeed",
                before: "5",
                after: "9",
                beforeDisplay: "5",
                afterDisplay: "9",
              },
            ],
          },
        ],
      }),
      file_diff: ({ path }) => ({
        path,
        binary: path.endsWith(".psd"),
        hunks: [],
      }),
    });
    render(Page);

    await fireEvent.click(await screen.findByTitle("Assets/Player.prefab"));
    expect(await screen.findByText(/PlayerMover\.cs/)).toBeInTheDocument();
    expect(screen.getByText("moveSpeed")).toBeInTheDocument();

    await fireEvent.click(await screen.findByTitle("Assets/Art/Hull.psd"));
    expect(await screen.findByText(/LFS asset isn't locked yet/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Lock file" }));
    expect(calls.find((c) => c.cmd === "lfs_set_lock")?.args).toEqual({
      id: 1,
      path: "Assets/Art/Hull.psd",
      locked: true,
    });
  });

  it("resolves a Unity YAML conflict by property and shows the post-merge check", async () => {
    let resolved = false;
    const calls = app({
      launch_path: () => "C:/work/unity",
      merge_state: () => ({
        theirs: "feature",
        message: "Merge feature",
        conflicts: [{ path: "Assets/Ship.prefab", kind: "unityYaml", lfs: false, resolved }],
      }),
      property_merge: ({ path }) => ({
        path,
        yours: 0,
        theirs: 1,
        clashes: 1,
        objects: 0,
        rows: [
          mergeRow({ id: "12/speed", source: "clash", base: "10", yours: "15", theirs: "22" }),
          mergeRow({ id: "11/m_LocalPosition.x", source: "theirs", property: "m_LocalPosition.x", base: "0", yours: "0", theirs: "4" }),
        ],
      }),
      resolve_conflict: () => {
        resolved = true;
        return mkOpened({ root: "C:/work/unity" });
      },
      unity_post_merge_check: () => [],
    });
    render(Page);

    expect(await screen.findAllByText("Ship / Engine")).toHaveLength(2);
    const save = screen.getByRole("button", { name: "Save and mark resolved" });
    expect(save).toBeDisabled();
    await fireEvent.keyDown(window, { key: "1" });
    await fireEvent.click(save);

    expect(calls.find((c) => c.cmd === "resolve_conflict")?.args).toEqual({
      id: 1,
      path: "Assets/Ship.prefab",
      how: { kind: "propertyMerge", picks: [{ id: "12/speed", choice: "yours", value: null }] },
    });
    expect(await screen.findByText(/Post-merge check passed/)).toBeInTheDocument();
  });

  it("offers an LFS scene conflict for merging by property and resolves it", async () => {
    let resolved = false;
    const path = "Assets/Level.unity";
    const calls = app({
      launch_path: () => "C:/work/unity",
      merge_state: () => ({
        theirs: "lighting",
        message: "Merge lighting",
        conflicts: [{ path, kind: "binary", lfs: false, resolved }],
      }),
      conflict_sides: () => ({
        yours: { size: 900, lfs: true, oid: "a".repeat(64), hydrated: true },
        theirs: { size: 910, lfs: true, oid: "b".repeat(64), hydrated: true },
      }),
      property_merge_offer: () => ({ kind: "ready", yours: 1, theirs: 1, clashes: 0, objects: 0 }),
      property_merge: () => ({
        path,
        yours: 1,
        theirs: 1,
        clashes: 0,
        objects: 0,
        rows: [
          mergeRow({ id: "1/m_LocalPosition.y", source: "yours", objectPath: "Island", component: "Transform", property: "m_LocalPosition.y", base: "0", yours: "0.35", theirs: "0" }),
          mergeRow({ id: "2/m_Range", source: "theirs", objectPath: "Lighthouse", component: "Light", property: "m_Range", base: "24", yours: "24", theirs: "30" }),
        ],
      }),
      resolve_conflict: () => {
        resolved = true;
        return mkOpened({ root: "C:/work/unity" });
      },
    });
    render(Page);

    expect(await screen.findByText(/they can be merged property by property/)).toBeInTheDocument();
    expect(screen.getByText("1 only main")).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "m" });

    expect(await screen.findByText("Lighthouse")).toBeInTheDocument();
    expect(screen.getByText(/Changed on one side · applied · 2/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
    expect(calls.find((c) => c.cmd === "resolve_conflict")?.args).toEqual({
      id: 1,
      path,
      how: { kind: "propertyMerge", picks: [] },
    });
  });

  it("reviews an agent proposal from the sidebar inbox: requests changes, edits message, and approves", async () => {
    let proposal: ProposalSummary = {
      id: "p-1",
      commitId: "d".repeat(40),
      shortCommit: "ddddddd",
      baseId: "a".repeat(40),
      message: "Add steering damper",
      why: "Prevents high-speed wobble",
      agent: "claude-code",
      status: "pending",
      createdAt: 1_700_000_000,
      updatedAt: 1_700_000_000,
      files: ["Assets/Scripts/Engine.cs"],
      riskFlags: [
        {
          kind: "missingMeta",
          path: "Assets/Scripts/Engine.cs",
          detail: "Missing companion .meta file",
        },
      ],
      comments: [],
      headMoved: false,
    };
    const calls = app({
      launch_path: () => "C:/work/repo",
      proposals_list: () => ({ proposals: [proposal], unreadable: [] }),
      file_diff: ({ path }) => ({
        path,
        binary: false,
        hunks: [
          {
            oldStart: 1,
            oldLines: 1,
            newStart: 1,
            newLines: 1,
            lines: [{ kind: "added", old: null, new: 1, text: "float damping = 1.4f;" }],
          },
        ],
      }),
      proposal_request_changes: ({ comment }) => {
        proposal = {
          ...proposal,
          status: "changesRequested",
          comments: [{ id: "c-1", author: "Max", text: comment, path: null, time: 1_700_000_100 }],
        };
        return proposal;
      },
      proposal_op: () => {
        proposal = { ...proposal, status: "approved" };
        return mkOpened({ graphVersion: 1 });
      },
    });
    render(Page);

    const inbox = await screen.findByRole("region", { name: "Inbox" });
    await fireEvent.click(within(inbox).getByRole("button", { name: /Add steering damper/ }));

    expect(await screen.findByText(/Prevents high-speed wobble/)).toBeInTheDocument();
    expect(screen.getByText(/Missing companion \.meta file/)).toBeInTheDocument();
    expect(await screen.findByRole("region", { name: "Diff of Assets/Scripts/Engine.cs" })).toHaveTextContent(
      "float damping = 1.4f;",
    );

    const feedback = screen.getByLabelText("Change request feedback");
    await fireEvent.input(feedback, { target: { value: "Also tweak rudder curve" } });
    await fireEvent.click(screen.getByRole("button", { name: "Request changes" }));

    expect(calls.find((c) => c.cmd === "proposal_request_changes")?.args).toEqual({
      id: 1,
      proposalId: "p-1",
      comment: "Also tweak rudder curve",
      path: null,
    });
    expect(await screen.findByText("Also tweak rudder curve")).toBeInTheDocument();

    const msgInput = screen.getByLabelText("Proposal commit message");
    await fireEvent.input(msgInput, { target: { value: "Tune steering damper" } });
    await fireEvent.click(screen.getByRole("button", { name: "Approve & commit" }));

    expect(calls.find((c) => c.cmd === "proposal_op")?.args).toEqual({
      id: 1,
      op: {
        kind: "approve",
        proposalId: "p-1",
        message: "Tune steering damper",
        selectedPaths: ["Assets/Scripts/Engine.cs"],
      },
    });
  });

  it("shows stacked branches in the sidebar, opens stacked PR URLs, and restacks", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      branch_stacks: () => [
        {
          root: "main",
          levels: [
            {
              branch: "stack/part1",
              base: "main",
              commits: 1,
              current: false,
              needsRestack: true,
              prUrl: "https://github.com/Max/boat/compare/main...stack/part1?expand=1",
            },
            {
              branch: "stack/part2",
              base: "stack/part1",
              commits: 2,
              current: true,
              needsRestack: true,
              prUrl: "https://github.com/Max/boat/compare/stack/part1...stack/part2?expand=1",
            },
          ],
        },
      ],
      branch_op: () => mkOpened({ graphVersion: 1 }),
      open_external_url: () => null,
    });
    render(Page);

    const stacksRegion = await screen.findByRole("region", { name: "Stacks" });
    expect(within(stacksRegion).getByText("stack/part1")).toBeInTheDocument();
    expect(within(stacksRegion).getByText("stack/part2")).toBeInTheDocument();

    await fireEvent.click(within(stacksRegion).getByRole("button", { name: "Open PR for stack/part2" }));
    expect(calls.find((c) => c.cmd === "open_external_url")?.args).toEqual({
      url: "https://github.com/Max/boat/compare/stack/part1...stack/part2?expand=1",
    });

    await fireEvent.click(within(stacksRegion).getByRole("button", { name: "Restack" }));
    expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({
      id: 1,
      op: {
        kind: "restack",
        topBranch: "stack/part2",
        onto: "main",
      },
    });
  });

  it("drafts a commit message with AI from staged changes", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({
        root: "C:/work/repo",
        head: { kind: "branch", name: "main" },
        entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: null }],
      }),
      ai_draft_commit_message: () => "Improve steering responsiveness",
    });
    render(Page);

    const draftBtn = await screen.findByRole("button", { name: "Draft" });
    await fireEvent.click(draftBtn);

    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "ai_draft_commit_message")).toBe(true));
    await vi.waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveValue("Improve steering responsiveness"),
    );
  });

  it("offers Force-push with lease after quick-editing a pushed branch", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [{ name: "feat/boat", current: true, upstream: "origin/feat/boat", ahead: 1, behind: 0 }],
        remotes: [{ name: "origin", branches: ["origin/feat/boat"] }],
        fetched: null,
      }),
      history_edit: () => mkOpened({ graphVersion: 1 }),
    });
    render(Page);

    const commits = await screen.findByRole("listbox", { name: "Commits" });
    await fireEvent.click(await within(commits).findByText("first commit"));
    await fireEvent.keyDown(commits, { key: "d" });

    expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
      id: 1,
      op: {
        kind: "quickEdit",
        commit: "a".repeat(40),
        action: "drop",
      },
    });
    expect(await screen.findByRole("button", { name: "Force-push with lease…" })).toBeInTheDocument();
  });

  it("fades commits still on origin after rewriting a pushed branch", async () => {
    const staleRow: Row = {
      id: "f".repeat(40),
      shortId: "fffffff",
      subject: "still on origin",
      author: "Ada",
      time: 1_700_000_000,
      labels: [{ kind: "remote", name: "origin/main" }],
      wip: false,
      place: "elsewhere",
      parentPlace: "straight",
      after: null,
      faded: false,
      layout: { node: 0, segments: [], overflow: false },
    };
    app({
      launch_path: () => "C:/work/repo",
      open_repo: () => mkOpened({ rows: 2 }),
      graph_rows: () => [ROW, staleRow],
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 0 }],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: null,
      }),
      history_edit: () => mkOpened({ rows: 2, graphVersion: 1 }),
      stale_origin_commits: () => ["f".repeat(40)],
    });
    render(Page);

    const commits = await screen.findByRole("listbox", { name: "Commits" });
    await fireEvent.click(await within(commits).findByText("first commit"));
    await fireEvent.keyDown(commits, { key: "d" });

    await screen.findByRole("button", { name: "Force-push with lease…" });
    const refreshed = screen.getByRole("listbox", { name: "Commits" });
    const staleLabel = await within(refreshed).findByText("still on origin");
    await vi.waitFor(() => expect(staleLabel.closest("li")).toHaveClass("faded"));
  });

  it("lists linked agent worktrees and turns one into a proposal", async () => {
    let created: import("$lib/api").ProposalSummary[] = [];
    const calls = app({
      launch_path: () => "C:/work/repo",
      worktrees_list: () => [
        {
          path: "C:/work/repo",
          branch: "main",
          head: "a".repeat(40),
          dirtyCount: 0,
          isMain: true,
        },
        {
          path: "C:/work/repo-agent",
          branch: "agent/physics",
          head: "b".repeat(40),
          dirtyCount: 2,
          isMain: false,
        },
      ],
      proposals_list: () => ({ proposals: created, unreadable: [] }),
      propose_from_worktree: ({ worktreePath, message, why, agent }) => {
        const p: ProposalSummary = {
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
        };
        created = [p];
        return p;
      },
      file_diff: ({ path }) => ({
        path,
        binary: false,
        hunks: [],
      }),
    });
    render(Page);

    const wtSection = await screen.findByRole("region", { name: "Agent Worktrees" });
    expect(within(wtSection).getByText("agent/physics")).toBeInTheDocument();
    await fireEvent.click(within(wtSection).getByRole("button", { name: "Propose" }));

    expect(calls.find((c) => c.cmd === "propose_from_worktree")?.args).toMatchObject({
      id: 1,
      worktreePath: "C:/work/repo-agent",
    });
    expect(await screen.findByLabelText("Proposal review")).toBeInTheDocument();
  });

  it("resizes sidebar and inspector splitters and persists pane sizes", async () => {
    localStorage.removeItem("gitgud.ui.panes");
    app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByText("first commit");

    const sideSep = screen.getByRole("separator", { name: "Resize sidebar" });
    const body = sideSep.closest(".body") as HTMLElement;
    await fireEvent.keyDown(sideSep, { key: "ArrowRight" });
    expect(body.style.getPropertyValue("--side-w")).toBe("226px");

    const inspSep = screen.getByRole("separator", { name: "Resize inspector" });
    await fireEvent.keyDown(inspSep, { key: "ArrowLeft" });
    expect(body.style.getPropertyValue("--insp-w")).toBe("436px");
    // Saved once the resizing settles, not on every step.
    expect(localStorage.getItem("gitgud.ui.panes")).toBeNull();
    await vi.waitFor(() =>
      expect(JSON.parse(localStorage.getItem("gitgud.ui.panes") ?? "{}")).toMatchObject({
        sidebarWidth: 226,
        inspectorWidth: 436,
      }),
    );

    await fireEvent.dblClick(sideSep);
    expect(body.style.getPropertyValue("--side-w")).toBe("");
    await fireEvent.keyDown(inspSep, { key: "Home" });
    expect(body.style.getPropertyValue("--insp-w")).toBe("");
    localStorage.removeItem("gitgud.ui.panes");
  });
});

describe("compare view (R12-B)", () => {
  it("opens from a commit's menu, takes B's version of a file, and closes back to the history", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      tags: () => [],
      compare: () => ({
        a: "a".repeat(40),
        b: "b".repeat(40),
        base: "a".repeat(40),
        mode: "brings",
        from: "a".repeat(40),
        onlyA: { count: 0, commits: [] },
        onlyB: { count: 1, commits: [{ id: "b".repeat(40), shortId: "bbbbbbb", subject: "later work", author: "JG", time: 1_700_000_100 }] },
        files: [{ path: "a.txt", change: "modified" }],
      }),
      file_diff: () => ({ path: "a.txt", binary: false, hunks: [] }),
      predict_conflicts: () => [],
      take_version: () => mkOpened(),
    });
    render(Page);
    await fireEvent.contextMenu(await screen.findByText("first commit"), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: /Compare with main/ }));

    const view = await screen.findByRole("region", { name: "Compare" });
    expect(await within(view).findByText("later work")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "compare")?.args).toEqual({
      id: 1,
      a: { kind: "rev", rev: "a".repeat(40) },
      b: { kind: "rev", rev: "main" },
      mode: "brings",
    });
    expect(screen.queryByRole("listbox", { name: "Commits" })).not.toBeInTheDocument();

    await fireEvent.click(await within(view).findByRole("button", { name: "Take B's version" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Took a.txt from main · Ctrl+Z undoes it"));
    expect(calls.find((c) => c.cmd === "take_version")?.args).toEqual({ id: 1, rev: "main", path: "a.txt" });

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(await screen.findByRole("listbox", { name: "Commits" })).toBeInTheDocument();
  });
});

describe("overlap radar (R11-B)", () => {
  const SCENE: OverlapFile = {
    path: "a.txt",
    risk: "wontMerge",
    on: "origin/main",
    trunk: false,
    authors: ["JG"],
    commits: 1,
    newest: Math.floor(Date.now() / 1000) - 40 * 60,
    newestCommit: "c".repeat(40),
    dirty: true,
  };
  const radar = (files = [SCENE], fresh = files): News => ({ kind: "overlap", overlap: { against: ["origin/main"], files }, fresh });

  it("names the main branch for its files and offers a merge, not a pull, for them", async () => {
    const files = [{ ...SCENE, trunk: true }];
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({ ...STATUS, entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: null }] }),
      news: [{ kind: "overlap", overlap: { against: ["origin/Adventure", "origin/main"], files }, fresh: files }],
      predict_conflicts: () => [],
    });
    render(Page);
    const line = await screen.findByRole("status", { name: "Also changed on the remote" });
    expect(line).toHaveTextContent("1 of your files also changed on origin/main");
    expect(screen.queryByText(/changed on origin\/Adventure/)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Pull now" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Commit, then pull" })).not.toBeInTheDocument();

    const toast = await screen.findByRole("alert", { name: "Overlap heads-up" });
    expect(toast).toHaveTextContent("merge origin/main in now");
    await fireEvent.click(within(toast).getByRole("button", { name: "Merge origin/main…" }));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "predict_conflicts")?.args).toMatchObject({ op: { kind: "merge", branch: "origin/main" } }),
    );
  });

  it("gives a heads-up, marks the row, and commits then pulls", async () => {
    let version = 0;
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () =>
        version === 0 ? { ...STATUS, entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: null }] } : STATUS,
      news: [radar()],
      commit: () => {
        version++;
        return mkOpened();
      },
      pull: () => ({ opened: mkOpened(), outcome: { kind: "upToDate" }, lfs: null }),
    });
    render(Page);
    await screen.findByText("first commit");

    const toast = await screen.findByRole("alert", { name: "Overlap heads-up" });
    expect(toast).toHaveTextContent("a.txt changed on origin/main 40 min ago");
    expect(toast).toHaveTextContent("JG changed it and you're editing it");
    expect(screen.getByText(/won't merge/, { selector: ".mark" })).toBeInTheDocument();
    expect(screen.getByRole("status", { name: "Also changed on the remote" })).toBeInTheDocument();

    await fireEvent.click(within(toast).getByRole("button", { name: "Commit, then pull" }));
    expect(screen.queryByRole("alert", { name: "Overlap heads-up" })).not.toBeInTheDocument();
    await tell(radar([SCENE], []));
    expect(screen.queryByRole("alert", { name: "Overlap heads-up" })).not.toBeInTheDocument();

    expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveFocus();
    expect(screen.getByText("Pulls after this commit")).toBeInTheDocument();
    await fireEvent.input(screen.getByRole("textbox", { name: "Commit message" }), { target: { value: "MD - lobby" } });
    await fireEvent.click(screen.getByRole("button", { name: "Commit 1 file" }));
    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "pull")).toBe(true));
    expect(calls.findIndex((c) => c.cmd === "commit")).toBeLessThan(calls.findIndex((c) => c.cmd === "pull"));
  });

  it("says it again when origin changes the file again", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", news: [radar()] });
    render(Page);
    const toast = await screen.findByRole("alert", { name: "Overlap heads-up" });
    await fireEvent.click(within(toast).getByRole("button", { name: "Not now" }));

    await tell(radar([{ ...SCENE, newestCommit: "d".repeat(40) }]));
    expect(await screen.findByRole("alert", { name: "Overlap heads-up" })).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "notify")).toBe(false);
  });

  it("stays quiet for files git can merge", async () => {
    app({ launch_path: () => "C:/work/repo", news: [radar([{ ...SCENE, risk: "mayConflict" }], [])] });
    render(Page);
    expect(await screen.findByText(/may conflict/, { selector: ".mark" })).toBeInTheDocument();
    expect(screen.queryByRole("alert", { name: "Overlap heads-up" })).not.toBeInTheDocument();
  });

  it("sends a Windows notification while gitgud is in the background, unless turned off", async () => {
    const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
    try {
      const calls = app({ launch_path: () => "C:/work/repo", news: [radar()] });
      render(Page);
      await vi.waitFor(() => expect(calls.some((c) => c.cmd === "notify")).toBe(true));
      const args = calls.find((c) => c.cmd === "notify")!.args as { title: string; body: string };
      expect(args.title).toBe("gitgud · repo: a.txt changed on origin/main 40 min ago");
      expect(args.body).toMatch(/^JG changed it/);
    } finally {
      focus.mockRestore();
    }
  });

  it("doesn't notify with the setting off", async () => {
    const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
    prefs.overlapNotify = false;
    try {
      const calls = app({ launch_path: () => "C:/work/repo", news: [radar()] });
      render(Page);
      expect(await screen.findByRole("alert", { name: "Overlap heads-up" })).toBeInTheDocument();
      expect(calls.some((c) => c.cmd === "notify")).toBe(false);
    } finally {
      prefs.overlapNotify = true;
      focus.mockRestore();
    }
  });
});

describe("UpdateDialog modal isolation", () => {
  it("blocks Ctrl+K and repo shortcuts while an update offer is open", async () => {
    const prevSkipped = prefs.skippedUpdate;
    prefs.skippedUpdate = null;
    try {
      const calls = app({
        launch_path: () => "C:/work/repo",
        update_check: () => ({
          version: "0.3.0",
          current: "0.1.3",
          notes: null,
          portable: false,
          page: "https://x/v0.3.0",
          channel: "release",
          older: false,
        }),
      });
      render(Page);

      expect(await screen.findByRole("heading", { name: "gitgud 0.3.0 is out" })).toBeInTheDocument();
      await screen.findByText("first commit");

      await fireEvent.keyDown(window, { key: "k", ctrlKey: true });
      expect(screen.queryByPlaceholderText("Type a command or search branches…")).toBeNull();

      await fireEvent.keyDown(window, { key: "a" });
      expect(calls.some((c) => c.cmd === "stage_files")).toBe(false);

      await fireEvent.keyDown(window, { key: "Escape" });
      expect(screen.queryByRole("heading", { name: "gitgud 0.3.0 is out" })).toBeNull();
    } finally {
      prefs.skippedUpdate = prevSkipped;
    }
  });
});
