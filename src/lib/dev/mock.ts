import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import type {
  Change,
  Commands,
  Conflict,
  GitChoice,
  GitInventory,
  HistoryPlan,
  LfsLock,
  LfsPlan,
  LibrarySnapshot,
  MergeRow,
  PartialState,
  MergeState,
  Opened,
  OpEntry,
  OverlapFile,
  PlanCommit,
  PropertyMerge,
  ProposalSummary,
  UnreadableProposal,
  RebaseState,
  RepoCache,
  RepoNews,
  Row,
  RowLayout,
  Status,
  TagInfo,
} from "$lib/api";
import { agentEntries, mockChangeStats } from "./mockAgent";
import { MockJobs } from "./mockJobs";
import { Failure } from "$lib/failure";
import { withScene } from "$lib/lfs/partial";
import { APP_VERSION } from "$lib/version";

/**
 * Dev-only fake backend so the UI can be looked at in a plain browser:
 * `pnpm dev`, then open `/?mock` (working copy) or `/?mock=merge` (a conflicted merge).
 * Shift+E on a commit opens the feature/stack history plan; any other base predicts a conflict.
 */
export function installMock(scenario: string) {
  const now = Math.floor(Date.now() / 1000);
  const jobs = new MockJobs();
  let graphVersion = 0;
  let commitGraphBuilt = false;
  let gitChoice: GitChoice = { mode: "auto" };
  let mockTick = 0;
  let keeping: ReturnType<typeof setTimeout> | undefined;
  let kept = false;
  const tell = (news: RepoNews) => void emit("repo-news", news);
  /** What the backend's background work tells once the repo is shown. */
  const keep = (id: number) => {
    const files = mockOverlaps(now);
    tell({ id, kind: "locks", locks: MOCK_LOCKS });
    tell({ id, kind: "overlap", overlap: { against: ["origin/main"], files }, fresh: kept ? [] : files.filter((f) => f.risk === "wontMerge") });
    if (mockLfsState) {
      const plan = mockLfsPlan(mockLfsState);
      const offers = plan.scenes.filter((s) => s.open && !s.on);
      tell({ id, kind: "follow", toDownload: plan.toDownload, ask: plan.toDownload.bytes > MOCK_ASK_ABOVE, offers, fresh: kept ? [] : offers });
    }
    kept = true;
  };
  const mockCache = (root: string, gb: number): RepoCache => ({
    root,
    previewBytes: Math.round(gb * 1024 ** 3),
    previewModels: Math.round(gb * 2900),
    previewTextures: Math.round(gb * 520),
    previewGeometry: 0,
    unityBytes: gb ? 14.6e6 : 0,
    metaFiles: gb ? 31204 : 0,
  });
  const mockCaches = new Map<string, RepoCache>();
  const gitInv = (): GitInventory => {
    const system = {
      path: "C:/Program Files/Git/cmd/git.exe",
      version: "2.55.0.windows.2",
      error: null,
      lfsVersion: "3.7.0",
      lfsOk: true,
      credentialHelpers: ["manager"],
      credentialManager: "2.8.0",
    };
    const embedded = {
      path: "C:/Users/Max/AppData/Local/gitgud/resources/git/cmd/git.exe",
      version: "2.56.1.windows.1",
      error: null,
      lfsVersion: "3.8.1",
      lfsOk: true,
      credentialHelpers: ["manager"],
      credentialManager: "2.9.1",
    };
    const custom =
      gitChoice.mode === "custom" ? { ...system, path: gitChoice.path, version: "2.47.1", credentialManager: null } : null;
    const pick = gitChoice.mode === "embedded" ? embedded : (custom ?? system);
    const source = gitChoice.mode === "embedded" ? "bundled" : gitChoice.mode === "custom" ? "custom" : "system";
    return {
      choice: gitChoice,
      active: { path: pick.path, version: pick.version!.split(".windows")[0], source },
      activeError: null,
      system,
      embedded,
      custom,
      minGit: "2.45.2",
      settingsPath: "C:/Users/Max/AppData/Roaming/com.happyrave.gitgud/git.json",
    };
  };
  let mockTags: TagInfo[] = [
    {
      name: "v0.4.2",
      target: "c000000000000000000000000000000000000000",
      shortTarget: "c000000",
      annotated: true,
      message: "Milestone 4 release candidate",
      time: now - 3600 * 24,
    },
  ];
  let mockUnreadable: UnreadableProposal[] = [];
  let mockProposals: ProposalSummary[] = [
    {
      id: "p-1",
      commitId: "p100000000000000000000000000000000000000",
      shortCommit: "p100000",
      baseId: "95e25c8000000000000000000000000000000000",
      message: "Tune boat steering damping",
      why: "Reduces oscillation at high speed",
      agent: "claude-code",
      status: "pending",
      createdAt: now - 180,
      updatedAt: now - 180,
      files: ["Assets/Scripts/Boat/Engine.cs"],
      riskFlags: [
        {
          kind: "missingMeta",
          path: "Assets/Scripts/Boat/Engine.cs",
          detail: "Missing companion .meta file",
        },
      ],
      comments: [],
      headMoved: false,
    },
  ];
  let mockLib: LibrarySnapshot = {
    version: 1,
    folders: [
      { id: "f-studio", name: "Studio", parentId: null, order: 0 },
      { id: "f-arcade", name: "Arcade", parentId: "f-studio", order: 0 },
    ],
    repos: [
      {
        id: "r-boat",
        name: "boat",
        path: "C:/Users/Max/Documents/Projects/boat",
        folderId: "f-arcade",
        pinned: true,
        order: 0,
        lastOpened: now - 120,
        cached: {
          path: "C:/Users/Max/Documents/Projects/boat",
          missing: false,
          branch: "master",
          detached: false,
          dirtyCount: 3,
          untrackedCount: 1,
          ahead: 1,
          behind: 0,
          fetchedAt: now - 300,
          locksHeld: 1,
          locksCheckedAt: now - 300,
          lastActivity: now - 120,
          host: "gitHub",
          isUnity: true,
          checkedAt: now - 10,
        },
      },
    ],
    tabs: { openPaths: [], activePath: null },
    undoAction: null,
    redoAction: null,
  };
  let stashed = false;
  const opened = (): Opened => ({
    id: 1,
    root: "C:/Users/Max/Documents/Projects/boat",
    rows: ROWS.length,
    graphVersion,
    graphOrder: "date",
    state: null,
    refsMoved: false,
  });

  const lane = (node: number, segments: RowLayout["segments"] = []): RowLayout => ({ node, segments, overflow: false });
  const through = (...lanes: number[]) => lanes.map((l) => ({ from: l, to: l, part: "through" as const }));
  const ROWS: Row[] = [
    { id: "w", shortId: "", subject: "Uncommitted changes", author: "", time: now, labels: [], wip: true, place: "elsewhere", parentPlace: "elsewhere", after: null, faded: false, layout: lane(0, [{ from: 0, to: 0, part: "bottom" }]) },
    {
      id: "p100000000000000000000000000000000000000",
      shortId: "p100000",
      subject: "Tune boat steering damping",
      author: "claude-code",
      time: now - 180,
      labels: [{ kind: "proposal", name: "proposal/claude-code" }],
      wip: false,
      place: "elsewhere",
      parentPlace: "elsewhere",
      after: null,
      faded: false,
      proposal: "p-1",
      layout: lane(1, [...through(0), { from: 1, to: 0, part: "bottom", stroke: "dashed" }]),
    },
    row("95e25c8", "Raise ClearShot camera rig", "Max", now - 120, [{ kind: "branch", name: "master", current: true }], lane(0, [{ from: 0, to: 0, part: "top" }, { from: 0, to: 0, part: "bottom" }])),
    row("3493748", "Move blimp camera right", "Max", now - 2460, [{ kind: "branch", name: "feature/stack", current: false }], lane(1, [...through(0), { from: 1, to: 1, part: "bottom" }])),
    row("6bb2f7d", "fixup! WIP engine thrust tweak", "Max", now - 2470, [], lane(1, [...through(0), { from: 1, to: 1, part: "top" }, { from: 1, to: 1, part: "bottom" }])),
    row("a1b2c3d", "Tune foam shader falloff", "Lea", now - 7200, [{ kind: "remote", name: "origin/master" }], lane(0, [...through(1), { from: 0, to: 0, part: "top" }, { from: 0, to: 0, part: "bottom" }])),
    row("4592a21", "WIP engine thrust tweak", "Max", now - 9000, [], lane(1, [...through(0), { from: 1, to: 1, part: "top" }, { from: 1, to: 0, part: "bottom" }])),
    row("6acf5f7", "Remove EmojiOne assets (#209)", "upstream", now - 30 * 86400, [{ kind: "branch", name: "conflict/theirs", current: false }, { kind: "branch", name: "hotfix/buoyancy", current: false }, { kind: "tag", name: "v0.4.2" }], lane(0, [{ from: 0, to: 0, part: "top" }, { from: 1, to: 0, part: "top" }, { from: 0, to: 0, part: "bottom" }])),
    ...Array.from({ length: 40 }, (_, i) =>
      row(`c${String(i).padStart(6, "0")}`, `Older work ${40 - i}`, i % 3 ? "Sam" : "Lea", now - (40 + i) * 86400, [], lane(0, [{ from: 0, to: 0, part: "top" }, { from: 0, to: 0, part: "bottom" }])),
    ),
  ];
  function row(id: string, subject: string, author: string, time: number, labels: Row["labels"], layout: RowLayout): Row {
    const place = layout.node === 1 ? "elsewhere" : id === "c000039" ? "first" : "straight";
    const parentPlace = id === "c000038" ? "first" : "straight";
    return { id: id.padEnd(40, "0"), shortId: id, subject, author, time, labels, wip: false, place, parentPlace, after: null, faded: false, layout };
  }

  let status: Status = {
    root: opened().root,
    head: { kind: "branch", name: "master" },
    entries: [
      { path: "Assets/Scripts/Boat/Engine.cs", kind: "tracked", index: "modified", worktree: "modified" },
      { path: "Assets/Art/Trees/Maps/TreeBillBoards_albedo.png", kind: "tracked", index: null, worktree: "modified", lfs: true },
      { path: "Assets/Scripts/Boat/Buoyancy.cs", kind: "tracked", index: null, worktree: "deleted" },
      { path: "notes.txt", kind: "untracked", index: null, worktree: null },
    ],
  };
  let merge: MergeState | null =
    scenario === "merge"
      ? {
          theirs: "conflict/theirs",
          message: "Merge branch 'conflict/theirs' into conflict/ours",
          conflicts: [
            { path: "Assets/Prefabs/ReplayCameras.prefab", kind: "unityYaml", lfs: false, resolved: false },
            { path: "Assets/scenes/_levels/level_Island.unity", kind: "binary", lfs: true, resolved: false },
            { path: "Assets/Scripts/Boat/Engine.cs", kind: "code", lfs: false, resolved: false },
            { path: "Assets/Art/Trees/Maps/TreeBillBoards_albedo.png", kind: "binary", lfs: true, resolved: false },
          ],
        }
      : null;
  if (merge) {
    status = { ...status, head: { kind: "branch", name: "conflict/ours" } };
  }
  // `/?mock&tabs=9`: that many repo tabs open (boat, then name-only ones), for the title bar's fit.
  const manyTabs = Number(new URLSearchParams(globalThis.location?.search ?? "").get("tabs") ?? 0);
  if (manyTabs > 1) {
    const names = ["escape1", "kraken-island", "gitgud", "mission-z-2", "playfield", "hyperdash", "3d-parts"];
    const paths = Array.from({ length: manyTabs - 1 }, (_, i) => `C:/Users/Max/Documents/Projects/${names[i % names.length]}${i >= names.length ? `-${i}` : ""}`);
    mockLib = { ...mockLib, tabs: { openPaths: [mockLib.repos[0].path, ...paths], activePath: mockLib.repos[0].path } };
  }
  // `/?mock&files=9000`: a big working copy (half edits, half new files) for timing the UI.
  const manyFiles = Number(new URLSearchParams(globalThis.location?.search ?? "").get("files") ?? 0);
  if (manyFiles > 0) {
    status = {
      ...status,
      entries: Array.from({ length: manyFiles }, (_, i) =>
        i % 2
          ? { path: `Assets/New/Sounds/clip_${i}.wav`, kind: "untracked" as const, index: null, worktree: null }
          : { path: `Assets/Old/Scripts/File${i}.cs`, kind: "tracked" as const, index: null, worktree: "modified" as const },
      ).sort((a, b) => a.path.localeCompare(b.path)),
    };
  }
  let commitFiles: { path: string; change: Change }[] = [
    { path: "Assets/Prefabs/ReplayCameras.prefab", change: "modified" },
    { path: "Assets/Scripts/Camera/ClearShot.cs", change: "added" },
  ];
  if (new URLSearchParams(globalThis.location?.search ?? "").has("agent")) {
    status = { ...status, entries: agentEntries() };
    // Every commit holds the agent session's files, for the commit view's tree and filter.
    commitFiles = agentEntries().map((e) => ({ path: e.path, change: e.worktree ?? e.index ?? "added" }));
  }
  const commitStats = () =>
    mockChangeStats(commitFiles.map((f) => ({ path: f.path, kind: "tracked" as const, index: f.change, worktree: null }))).staged;
  /** Stage / unstage move entries between the sides, as the real backend's status would. */
  function moveSide(paths: string[], toIndex: boolean) {
    const set = new Set(paths);
    status = {
      ...status,
      entries: status.entries.map((e) => {
        if (!set.has(e.path)) {
          return e;
        }
        if (toIndex) {
          return { ...e, kind: "tracked" as const, index: e.kind === "untracked" ? ("added" as const) : (e.worktree ?? e.index), worktree: null };
        }
        return e.index === "added"
          ? { ...e, kind: "untracked" as const, index: null, worktree: null }
          : { ...e, worktree: e.worktree ?? e.index, index: null };
      }),
    };
  }
  const log: OpEntry[] = [
    { id: 3, time: now - 300, action: "Stage Assets/Scripts/Boat/Engine.cs", undone: false, paths: [] },
    { id: 2, time: now - 900, action: "Discard Assets/Scripts/Boat/Old.cs", undone: false, paths: ["Assets/Scripts/Boat/Old.cs"] },
    { id: 1, time: now - 1800, action: "Commit \"Raise ClearShot camera rig\"", undone: false, paths: [] },
  ];
  let rebaseState: RebaseState | null = null;

  const planCommit = (r: Row, action: PlanCommit["action"] = "pick"): PlanCommit => ({
    id: r.id,
    shortId: r.shortId,
    subject: r.subject,
    message: r.subject,
    author: r.author,
    time: r.time,
    action,
  });
  const PLAN: HistoryPlan = {
    branch: "feature/stack",
    base: ROWS[6].id,
    baseShort: ROWS[6].shortId,
    baseSubject: ROWS[6].subject,
    commits: [planCommit(ROWS[2]), planCommit(ROWS[3], "fixup"), planCommit(ROWS[5])],
    dependents: [],
    pushed: "origin/feature/stack",
  };
  /** The plan's after rows, newest first, drawn dashed above the faded commits. */
  let ghosts: { subject: string; tag: string }[] = [];
  const dashed = (segments: RowLayout["segments"]) => segments.map((s) => ({ ...s, stroke: "dashed" as const }));
  const previewRows = (): Row[] => [
    ROWS[0],
    ROWS[1],
    ...ghosts.map((g, i) => ({
      ...ROWS[2],
      id: "",
      shortId: "",
      author: "",
      labels: [],
      subject: g.subject,
      after: g.tag,
      layout: lane(1, [...through(0), ...dashed([...(i ? [{ from: 1, to: 1, part: "top" as const }] : []), { from: 1, to: 1, part: "bottom" }])]),
    })),
    ...[2, 3, 4, 5].map((i) => (i === 4 ? { ...ROWS[i], layout: lane(0, [...dashed(through(1)), ...through(2), { from: 0, to: 0, part: "top" }, { from: 0, to: 0, part: "bottom" }]) } : { ...ROWS[i], faded: true, layout: lane(2, [...through(0), ...dashed(through(1)), ...(i > 2 ? [{ from: 2, to: 2, part: "top" as const, stroke: "faded" as const }] : []), { from: 2, to: 2, part: "bottom", stroke: "faded" }]) })),
    { ...ROWS[6], layout: lane(0, [{ from: 0, to: 0, part: "top" }, ...dashed([{ from: 1, to: 0, part: "top" }]), { from: 2, to: 0, part: "top", stroke: "faded" }, { from: 0, to: 0, part: "bottom" }]) },
    ...ROWS.slice(7),
  ];
  const resolve = (path: string, how: string) => {
    const mark = (c: Conflict) => (c.path === path ? { ...c, resolved: true, how } : c);
    if (merge) {
      const conflicts = merge.conflicts.map(mark);
      const lines = conflicts.map((c) => `- ${c.path}: ${c.how ?? "resolved"}`).join("\n");
      const git = merge.message.split("\n\nConflicts resolved:")[0];
      merge = { ...merge, conflicts, message: `${git}\n\nConflicts resolved:\n${lines}` };
    }
    if (rebaseState) {
      rebaseState = { ...rebaseState, conflicts: rebaseState.conflicts.map(mark) };
    }
    return opened();
  };

  const handlers: {
    [K in keyof Commands]: (args: Commands[K]["args"]) => Commands[K]["result"] | Promise<Commands[K]["result"]>;
  } = {
    git_info: () => ({ path: "C:/Program Files/Git/cmd/git.exe", version: "2.56.1", source: "system" }),
    launch_path: () => (manyTabs > 1 ? null : opened().root),
    set_text_size: () => null,
    open_repo: () => opened(),
    close_repo: () => null,
    refresh_repo: () => opened(),
    set_repo_shown: ({ id, shown }) => {
      if (shown) {
        clearTimeout(keeping);
        keeping = setTimeout(() => keep(id), 1500);
      }
      return null;
    },
    refresh_locks: ({ id }) => {
      tell({ id, kind: "locks", locks: MOCK_LOCKS });
      return null;
    },
    set_graph_order: () => null,
    repo_state: () => {
      const done = log.findIndex((e) => !e.undone);
      const undone = done < 0 ? log : log.slice(0, done);
      return {
        read: 0,
        status,
        merge,
        rebase: rebaseState,
        sequencer: null,
        undo: done < 0 ? null : log[done].action,
        redo: undone.at(-1)?.action ?? null,
      };
    },
    predict_rebase: () => ({
      commits: 3,
      behind: 1,
      conflict: { step: 1, shortId: "4592a21", subject: "WIP engine thrust tweak", paths: ["Assets/Scripts/Boat/Engine.cs"] },
    }),
    repo_merge_op: ({ op }) => {
      if (op.kind === "merge") {
        return opened();
      }
      if (op.kind === "mergeCommit") {
        merge = null;
        graphVersion++;
        return opened();
      }
      if (op.kind === "mergeAbort") {
        merge = null;
        return opened();
      }
      if (op.kind === "rebase") {
        rebaseState = {
          branch: "feature/stack",
          onto: "master",
          step: 1,
          total: 3,
          subject: "WIP engine thrust tweak",
          conflicts: [{ path: "Assets/Scripts/Boat/Engine.cs", kind: "code", lfs: false, resolved: false }],
          editing: false,
        };
        return opened();
      }
      if (op.kind === "rebaseStep") {
        rebaseState = null;
        return opened();
      }
      return opened();
    },
    history_plan: () => PLAN,
    plan_preview: ({ onto, steps }) => {
      const kept = steps.filter((s) => s.action !== "drop" && s.action !== "squash" && s.action !== "fixup");
      ghosts = kept.map((s) => {
        const c = PLAN.commits.find((p) => p.id === s.id)!;
        const tags = [s.action === "reword" && s.message ? "reworded" : "", onto !== PLAN.base && c.shortId === "4592a21" ? "⚠ conflict" : ""];
        return { subject: (s.message ?? c.subject).split("\n")[0], tag: tags.filter(Boolean).join(", ") };
      });
      let n = 0;
      return {
        prediction: {
          steps: steps.map((s) => {
            if (s.action === "drop") {
              return { id: s.id, step: null, outcome: { kind: "dropped" as const } };
            }
            n++;
            const conflict = onto !== PLAN.base && s.id.startsWith("4592a21");
            return { id: s.id, step: steps.filter((t) => t.action !== "drop").length - n + 1, outcome: conflict ? { kind: "conflict" as const, paths: ["Assets/Scripts/Boat/Engine.cs"], tree: "t" } : { kind: "clean" as const } };
          }),
          before: steps.length,
          after: kept.length,
          changed: onto !== PLAN.base ? null : steps.some((s) => s.action === "drop") ? 2 : 0,
        },
        rows: previewRows().length,
      };
    },
    preview_rows: ({ start, count }) => previewRows().slice(start, start + count),
    plan_preview_end: () => null,
    predicted_file: () => "public float thrust;\n<<<<<<< master\n    var thrust = torque.Lookup(rpm);\n=======\n    var thrust = power.Evaluate(rpm) * horsePower;\n>>>>>>> 4592a21 (WIP engine thrust tweak)\n}\n",
    history_edit: () => opened(),
    op_log: () => log,
    graph_rows: ({ start, count }) => ROWS.slice(start, start + count),
    graph_find: ({ query, inFiles }) =>
      inFiles
        ? query.trim().length > 2 && "engine.cs".includes(query.trim().toLowerCase())
          ? [3, 5]
          : []
        : ROWS.flatMap((r, i) => (!r.wip && `${r.subject} ${r.author}`.toLowerCase().includes(query.toLowerCase()) ? [i] : [])),
    graph_row_of: ({ commit }) => {
      const i = ROWS.findIndex((r) => r.id === commit);
      return i < 0 ? null : i;
    },
    repo_refs_extras: () => ({
      unity: {
        isUnity: true,
        projectRoot: opened().root,
        editorOpen: false,
        editorVersion: "6000.0.12f1",
        smartMergeConfigured: false,
        smartMergeToolPath: "C:/Program Files/Unity/Hub/Editor/6000.0.12f1/Editor/Data/Tools/UnityYAMLMerge.exe",
        detectedEditors: ["C:/Program Files/Unity/Hub/Editor/6000.0.12f1/Editor/Data/Tools/UnityYAMLMerge.exe"],
      },
      unityError: null,
      branches: {
        local: [
          { name: merge ? "conflict/ours" : "master", current: true, upstream: "origin/master", ahead: 1, behind: 0 },
          { name: "conflict/theirs", current: false, upstream: null, ahead: 0, behind: 0 },
          { name: "feature/stack", current: false, upstream: "origin/feature/stack", ahead: 3, behind: 0 },
          { name: "hotfix/buoyancy", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [{ name: "origin", branches: ["origin/master", "origin/feature/stack"] }],
        fetched: now - 720,
      },
      branchError: null,
      stashes: stashed
        ? [{ index: 0, id: "5".repeat(40), shortId: "5555555", message: "before switching to hotfix/buoyancy", branch: "master", time: now, parentId: ROWS[2].id, leftFor: "hotfix/buoyancy" }]
        : [],
      stashError: null,
      lfs: {
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      },
      lfsError: null,
      tags: [...mockTags],
      tagsError: null,
      stacks: [
        {
          root: "master",
          levels: [
            {
              branch: "feature/camera-rig",
              base: "master",
              commits: 1,
              current: false,
              needsRestack: true,
              prUrl: "https://github.com/Max/boat/compare/master...feature/camera-rig?expand=1",
            },
            {
              branch: "feature/stack",
              base: "feature/camera-rig",
              commits: 2,
              current: false,
              needsRestack: true,
              prUrl: "https://github.com/Max/boat/compare/feature/camera-rig...feature/stack?expand=1",
            },
          ],
        },
      ],
      stacksError: null,
      worktrees: [
        {
          path: "C:/Users/Max/Documents/Projects/boat-agent",
          branch: "agent/steering",
          head: "95e25c8000000000000000000000000000000000",
          dirtyCount: 2,
          isMain: false,
        },
      ],
      worktreesError: null,
    }),
    repo_status_extras: ({ includeStats }) => ({
      changeStats: includeStats === false ? null : mockChangeStats(status.entries),
      changeStatsError: null,
      proposals: { proposals: mockProposals.map((p) => ({ ...p, comments: [...p.comments] })), unreadable: mockUnreadable },
      proposalsError: null,
    }),
    branch_times: () => ({
      "refs/heads/conflict/theirs": now - 9000,
      "refs/heads/feature/stack": now - 4 * 86400,
      "refs/heads/hotfix/buoyancy": now - 40 * 86400,
    }),
    file_diff: ({ target, path }) => {
      if (target.kind === "worktree") {
        return {
          path,
          binary: path.endsWith(".png"),
          hunks: [
            {
              oldStart: 3,
              oldLines: 4,
              newStart: 3,
              newLines: 5,
              lines: [
                { kind: "context", old: 3, new: 3, text: "using Unity.Collections;" },
                { kind: "context", old: 4, new: 4, text: "using Unity.Mathematics;" },
                { kind: "removed", old: 5, new: null, text: "using WaterSystem.Legacy;" },
                { kind: "added", old: null, new: 5, text: "using WaterSystem;" },
                { kind: "added", old: null, new: 6, text: "// engine uses power curve" },
                { kind: "context", old: 6, new: 7, text: "" },
              ],
            },
          ],
        };
      }
      if (target.kind === "commit") {
        return {
          path,
          binary: false,
          hunks: [{ oldStart: 117, oldLines: 2, newStart: 117, newLines: 2, lines: [
            { kind: "context", old: 117, new: 117, text: "  m_GameObject: {fileID: 2671655050577180351}" },
            { kind: "removed", old: 118, new: null, text: "  m_LocalPosition: {x: 4.409273, y: 38.868496, z: 72.38463}" },
            { kind: "added", old: null, new: 118, text: "  m_LocalPosition: {x: 5.0, y: 38.868496, z: 72.38463}" },
          ] }],
        };
      }
      if (target.kind === "stash") {
        return { path, binary: false, hunks: [] };
      }
      if (target.kind === "proposal") {
        return {
          path,
          binary: false,
          hunks: [
            {
              oldStart: 12,
              oldLines: 4,
              newStart: 12,
              newLines: 5,
              lines: [
                { kind: "context", old: 12, new: 12, text: "    float rudder = Input.GetAxis(\"Horizontal\");" },
                { kind: "removed", old: 13, new: null, text: "    float damping = 0.8f;" },
                { kind: "added", old: null, new: 13, text: "    float damping = 1.4f;" },
                { kind: "added", old: null, new: 14, text: "    rudder *= Mathf.Clamp01(1f - speed * 0.02f);" },
                { kind: "context", old: 14, new: 15, text: "    ApplySteer(rudder, damping);" },
              ],
            },
          ],
        };
      }
      return {
        path,
        binary: false,
        hunks: [
          {
            oldStart: 10,
            oldLines: 2,
            newStart: 10,
            newLines: 2,
            lines: [
              { kind: "context", old: 10, new: 10, text: "    public float thrust = 4f;" },
              { kind: "removed", old: 11, new: null, text: "    public float drag = 0.2f;" },
              { kind: "added", old: null, new: 11, text: "    public float drag = 0.35f;" },
            ],
          },
        ],
      };
    },
    commit_detail: ({ commit }) => ({
      id: commit,
      shortId: commit.slice(0, 7),
      subject: ROWS.find((r) => r.id === commit)?.subject ?? "",
      body: "Moves the rig up so the camera clears the pier.",
      author: { name: "Max", email: "max@example.invalid", time: now - 120 },
      committer: { name: "Max", email: "max@example.invalid", time: now - 120 },
      parents: ["a1b2c3d".padEnd(40, "0")],
      files: commitFiles,
    }),
    diff_stats: ({ target }) => {
      if (target.kind === "commit") {
        return commitStats();
      }
      if (target.kind === "stash") {
        return [];
      }
      return [
        { path: "Assets/Prefabs/ReplayCameras.prefab", added: 42, removed: 18, binary: false, eolOnly: false },
        { path: "Assets/Scripts/Camera/ClearShot.cs", added: 64, removed: 0, binary: false, eolOnly: false },
        { path: "Assets/Scripts/Boat/Engine.cs", added: 7, removed: 3, binary: false, eolOnly: false },
        { path: "Assets/Scripts/Boat/Buoyancy.cs", added: 0, removed: 71, binary: false, eolOnly: false },
        { path: "Assets/scenes/_levels/level_Island.unity", added: 18, removed: 0, binary: false, eolOnly: false },
      ];
    },
    predict_conflicts: ({ op }) =>
      op.kind === "merge" && op.branch.includes("theirs")
        ? ["Assets/Scripts/Boat/Engine.cs", "Assets/Prefabs/ReplayCameras.prefab"]
        : [],
    conflict_text: ({ path }) => ({
      finalNewline: true,
      chunks: path.endsWith(".prefab")
        ? [
            { kind: "same", lines: ["--- !u!4 &571479311832868573", "Transform:", "  m_GameObject: {fileID: 2671655050577180351}"] },
            { kind: "conflict", yours: ["  m_LocalPosition: {x: 1.0, y: 38.868496, z: 72.38463}"], base: ["  m_LocalPosition: {x: 4.409273, y: 38.868496, z: 72.38463}"], theirs: ["  m_LocalPosition: {x: 2.0, y: 38.868496, z: 72.38463}"] },
            { kind: "same", lines: ["  m_LocalScale: {x: 1, y: 1, z: 1}"] },
          ]
        : [
            { kind: "same", lines: ["using UnityEngine;", "using Unity.Collections;", "using Unity.Mathematics;", "using WaterSystem;"] },
            { kind: "conflict", yours: ["// ours: engine uses power curve"], base: [], theirs: ["// theirs: engine uses torque table"] },
            { kind: "same", lines: ["", "namespace BoatAttack", "{", "    public class Engine : MonoBehaviour", "    {", "        public float horsePower = 18f;", "        public AnimationCurve torqueCurve;", "        public float steeringTorque = 5f;", "        public float idleRpm = 900f;", "        public float maxRpm = 6200f;", "        private Rigidbody rb;"] },
            { kind: "conflict", yours: ["        var thrust = power.Evaluate(rpm) * horsePower;"], base: ["        var thrust = horsePower;"], theirs: ["        var thrust = torque.Lookup(rpm) * gearRatio;", "        thrust *= efficiency;"] },
            { kind: "same", lines: ["        rb.AddForce(transform.forward * thrust);", "    }", "}"] },
          ],
    }),
    conflict_sides: () => ({
      yours: { size: 2_034_112, lfs: true, oid: "a".repeat(64), hydrated: true },
      theirs: { size: 2_076_180, lfs: true, oid: "b".repeat(64), hydrated: true },
    }),
    resolve_conflict: ({ path, how }) =>
      how.kind === "with"
        ? resolve(path, how.how)
        : how.kind === "side"
          ? resolve(path, `keep ${how.side}`)
          : resolve(path, "merged by property"),
    worktree_mutate: ({ action }) => {
      if (action.kind === "stage") {
        moveSide(action.paths, true);
      } else if (action.kind === "unstage") {
        moveSide(action.paths, false);
      }
      return opened();
    },
    commit: () => opened(),
    branch_op: ({ op }) => {
      if (op.kind === "checkout" && op.branch === "hotfix/buoyancy") {
        throw new Failure("error: Your local changes to the following files would be overwritten by checkout:\n\tAssets/Scripts/Boat/Engine.cs\nAborting", "editsInTheWay", {
          files: ["Assets/Scripts/Boat/Engine.cs"],
        });
      }
      if (op.kind === "stashAndCheckout") {
        stashed = true;
      }
      if (op.kind === "restack") {
        graphVersion += 1;
      }
      return opened();
    },
    revert_op: ({ target }) => ({ opened: opened(), action: target.kind === "to" ? log[1].action : log[0].action }),
    restore_files: () => opened(),
    fetch: () => jobs.run("fetch", "Fetch", ["Fetch", "Update view"], [], opened),
    cancel_task: () => true,
    jobs_list: jobs.list,
    job_detail: jobs.detail,
    cancel_job: jobs.cancel,
    jobs_dismiss: ({ ids }) => jobs.dismiss(ids ? { ids } : {}),
    pull: () =>
      jobs.run(
        "pull",
        "Pull origin/master",
        ["Fetch", "LFS files", "Update files", "Update view"],
        ["Assets/Art/Boat/hull_albedo.png", "Assets/Art/Boat/hull_normal.png", "Assets/Art/Sky/clouds.psd", "Assets/Models/boat.fbx"],
        () => ({ opened: opened(), outcome: { kind: "fastForwarded" as const }, lfs: null }),
      ),
    push_info: () => ({
      branch: "master",
      remote: "origin",
      remoteBranch: "master",
      upstream: "origin/master",
      ahead: 1,
      behind: 0,
      needsForce: false,
      commits: [{ shortId: "95e25c8", subject: "Raise ClearShot camera rig" }],
      remotes: ["origin"],
      prUrl: "https://github.com/Max/boat/pull/new/master",
    }),
    push: () => jobs.run("push", "Push master", ["Push", "Update view"], [], () => ({ opened: opened(), stillLocked: [] })),
    checkout_options: ({ commit }) => [
      { kind: "switch", branch: "main" },
      { kind: "detach", commit },
    ],
    head_commit_message: () => "Raise ClearShot camera rig",
    reset: () => opened(),
    stash_detail: () => ({
      id: "0".repeat(40),
      shortId: "0000000",
      subject: "WIP on master",
      body: "",
      author: { name: "Max", email: "max@example.invalid", time: now - 300 },
      committer: { name: "Max", email: "max@example.invalid", time: now - 300 },
      parents: [],
      files: [],
    }),
    stash_op: () => opened(),
    ignore_path: () => opened(),
    config_get_identity: ({ id }) => ({
      userName: id != null ? "Max Local" : "Max",
      userEmail: "max@example.invalid",
    }),
    config_set_identity: () => null,
    git_inventory: () => gitInv(),
    git_set_choice: ({ choice }) => {
      gitChoice = choice;
      return gitInv();
    },
    git_latest: () => ({ version: "2.56.1.windows.1", systemBehind: true }),
    git_update_system: () => ({ kind: "installerStarted", message: "" }),
    git_install_system: () => null,
    git_config_compare: () => [
      { scope: "system", key: "http.sslbackend", system: ["openssl"], embedded: ["schannel"], differs: true },
      { scope: "system", key: "core.editor", system: ["code --wait"], embedded: [], differs: true },
      { scope: "system", key: "core.autocrlf", system: ["true"], embedded: ["true"], differs: false },
      { scope: "global", key: "user.name", system: ["Max"], embedded: ["Max"], differs: false },
    ],
    git_check_remote: () => ({
      remote: "origin",
      url: "git@github.com:j2studio/boat.git",
      ok: true,
      elapsedMs: 412,
      message: null,
    }),
    remote_list: () => [
      {
        name: "origin",
        url: "https://github.com/j2studio/boat.git",
        pushUrl: null,
        transport: "https",
        swapped: "git@github.com:j2studio/boat.git",
        web: "https://github.com/j2studio/boat",
      },
    ],
    remote_mutate: ({ op }) => {
      if (op.kind === "setUrl") {
        return [{ name: op.name, url: op.url, pushUrl: null, transport: op.url.includes("://") ? "https" : "ssh", swapped: null, web: null }];
      }
      if (op.kind === "add") {
        return [{ name: op.name, url: op.url, pushUrl: null, transport: "ssh", swapped: null, web: null }];
      }
      if (op.kind === "rename") {
        return [{ name: op.to, url: "git@github.com:j2studio/boat.git", pushUrl: null, transport: "ssh", swapped: null, web: null }];
      }
      return [];
    },
    ssh_overview: () => ({
      client: "C:/Program Files/Git/usr/bin/ssh.exe",
      version: "OpenSSH_10.6p1, OpenSSL 3.5.9",
      dir: "C:/Users/max/.ssh",
      agent: false,
      keys: ["bitbucket_work", "github_2024"].map((name) => ({
        name,
        path: `C:/Users/max/.ssh/${name}`,
        kind: "ED25519",
        bits: 256,
        fingerprint: `SHA256:${name}`,
        comment: "max@example.invalid",
        passphrase: false,
        loaded: false,
        publicKey: `ssh-ed25519 AAAAC3Nza ${name}`,
      })),
      hosts: [
        { target: { user: "git", host: "ssh.bitbucket.org", port: null }, remotes: ["origin"], keys: [], configured: false, known: true },
        { target: { user: null, host: "github.com", port: null }, remotes: [], keys: ["github_2024"], configured: true, known: true },
      ],
    }),
    ssh_test: ({ key }) =>
      key === "bitbucket_work"
        ? { ok: true, unknownHost: false, message: "authenticated via ssh key." }
        : { ok: false, unknownHost: false, message: "git@ssh.bitbucket.org: Permission denied (publickey)." },
    ssh_scan_host: ({ host }) => [{ line: `${host} ssh-ed25519 AAAA`, kind: "ED25519", fingerprint: "SHA256:mockhost" }],
    ssh_configure: () => null,
    ssh_generate: ({ name, comment }) => ({
      name,
      path: `C:/Users/max/.ssh/${name}`,
      kind: "ED25519",
      bits: 256,
      fingerprint: `SHA256:${name}`,
      comment,
      passphrase: false,
      loaded: false,
      publicKey: `ssh-ed25519 AAAAC3Nza ${comment}`,
    }),
    app_stats: () => {
      mockTick += 1;
      const spike = mockTick % 25 > 18 ? 55 + ((mockTick * 37) % 40) : 0;
      return {
        cpu: Math.min(100, 1 + ((mockTick * 7) % 4) + spike),
        appBytes: 138e6,
        viewBytes: 296e6 + spike * 4e6,
        gitBytes: spike ? 24e6 : 0,
      };
    },
    repo_caches: ({ roots }) => roots.map((root) => mockCaches.get(root) ?? mockCache(root, 0.6 + (root.length % 7) / 10)),
    clear_repo_caches: ({ root }) => {
      mockCaches.set(root, mockCache(root, 0));
      return mockCaches.get(root)!;
    },
    unity_meta_issues: () => [],
    unity_remerge_conflicts: () => opened(),
    unity_setup_and_remerge: () => ({
      opened: opened(),
      unity: {
        isUnity: true,
        projectRoot: opened().root,
        editorOpen: false,
        editorVersion: "6000.0.12f1",
        smartMergeConfigured: true,
        smartMergeToolPath: "C:/Program Files/Unity/Hub/Editor/6000.0.12f1/Editor/Data/Tools/UnityYAMLMerge.exe",
        detectedEditors: ["C:/Program Files/Unity/Hub/Editor/6000.0.12f1/Editor/Data/Tools/UnityYAMLMerge.exe"],
      },
    }),
    unity_confirm_verify: () => opened(),
    unity_check_open_assets: () => false,
    file_stamp: () => "same",
    lfs_set_lock: () => null,
    lfs_locks_in_push: () => MOCK_LOCKS,
    tag_op: ({ op }) => {
      if (op.kind === "create") {
        const hex = (op.target ?? "c000000000000000000000000000000000000000").padEnd(40, "0");
        mockTags = [
          {
            name: op.name,
            target: hex,
            shortTarget: hex.slice(0, 7),
            annotated: Boolean(op.message?.trim()),
            message: op.message?.trim() || null,
            time: Math.floor(Date.now() / 1000),
          },
          ...mockTags.filter((t) => t.name !== op.name),
        ];
      } else {
        mockTags = mockTags.filter((t) => t.name !== op.name);
      }
      graphVersion += 1;
      return opened();
    },
    remote_tag_op: () => null,
    file_history: ({ path }) => [
      {
        id: "c000000000000000000000000000000000000000",
        shortId: "c000000",
        subject: `Refine ${path}`,
        author: "Max",
        time: now - 3600 * 4,
        change: "modified",
        path,
      },
      {
        id: "b000000000000000000000000000000000000000",
        shortId: "b000000",
        subject: `Add ${path}`,
        author: "Max",
        time: now - 3600 * 48,
        change: "added",
        path,
      },
    ],
    blame_file: ({ path }) => [
      {
        lineNo: 1,
        commit: "b000000000000000000000000000000000000000",
        shortCommit: "b000000",
        author: "Max",
        time: now - 3600 * 48,
        summary: `Add ${path}`,
        text: "using UnityEngine;",
      },
      {
        lineNo: 2,
        commit: "b000000000000000000000000000000000000000",
        shortCommit: "b000000",
        author: "Max",
        time: now - 3600 * 48,
        summary: `Add ${path}`,
        text: "",
      },
      {
        lineNo: 3,
        commit: "c000000000000000000000000000000000000000",
        shortCommit: "c000000",
        author: "Max",
        time: now - 3600 * 4,
        summary: `Refine ${path}`,
        text: "public sealed class BoatController : MonoBehaviour {}",
      },
    ],
    op_log_maintenance: () => ({
      entryCount: log.length,
      totalBytes: log.length * 512,
      prunableCount: 0,
      reclaimableBytes: 0,
    }),
    outside_reflog: () => [
      {
        id: "c000000000000000000000000000000000000000",
        shortId: "c000000",
        selector: "HEAD@{0}",
        action: "commit: Polish physics dampening",
        time: now - 1800,
      },
    ],
    has_commit_graph: () => commitGraphBuilt,
    write_commit_graph: () => {
      commitGraphBuilt = true;
      return null;
    },
    unity_diff: ({ target, path }) => {
      if (target.kind === "compare") {
        throw "not in the mock";
      }
      if (target.kind === "commit") {
        return {
          path,
          addedObjects: 0,
          removedObjects: 0,
          modifiedProperties: 1,
          objects: [
            {
              fileId: "1140002",
              objectPath: "Boat",
              component: "BoatController.cs",
              kind: "modified",
              properties: [
                {
                  property: "maxSpeed",
                  before: "12",
                  after: "14",
                  beforeDisplay: "12",
                  afterDisplay: "14",
                },
              ],
            },
          ],
        };
      }
      return {
        path,
        addedObjects: 0,
        removedObjects: 0,
        modifiedProperties: 2,
        objects: [
          {
            fileId: "400001",
            objectPath: "Boat / Hull",
            component: "Transform",
            kind: "modified",
            properties: [
              {
                property: "m_LocalPosition",
                before: "{x: 0, y: 0, z: 0}",
                after: "{x: 0, y: 1.5, z: 0}",
                beforeDisplay: "{x: 0, y: 0, z: 0}",
                afterDisplay: "{x: 0, y: 1.5, z: 0}",
              },
            ],
          },
          {
            fileId: "1140002",
            objectPath: "Boat",
            component: "BoatController.cs",
            kind: "modified",
            properties: [
              {
                property: "maxSpeed",
                before: "14",
                after: "18",
                beforeDisplay: "14",
                afterDisplay: "18",
              },
            ],
          },
        ],
      };
    },
    property_merge_offer: ({ path }) =>
      path.endsWith("level_Island.unity")
        ? { kind: "ready", yours: 4, theirs: 4, clashes: 3, objects: 2 }
        : { kind: "unavailable", reason: "it isn't a Unity YAML file" },
    property_merge: ({ path }) => ({
      path,
      ...MOCK_PROPERTY_MERGE,
    }),
    property_merge_validate: () => ({ unresolved: 0, issues: [] }),
    unity_post_merge_check: () => [],
    unity_repo_setup: ({ apply }) => ({
      isUnity: true,
      hasGitignore: true,
      gitignoreMissing: [],
      hasGitattributes: true,
      gitattributesMissing: apply ? [] : ["*.png filter=lfs diff=lfs merge=lfs -text"],
      forceTextOk: true,
      serializationMode: 2,
    }),
    proposal_op: ({ op }) => {
      if (op.kind === "remove") {
        mockUnreadable = mockUnreadable.filter((u) => u.id !== op.proposalId);
        return opened();
      }
      if (op.kind === "approve") {
        mockProposals = mockProposals.map((p) => (p.id === op.proposalId ? { ...p, status: "approved", updatedAt: now } : p));
        graphVersion += 1;
        return opened();
      }
      mockProposals = mockProposals.map((p) => (op.proposalIds.includes(p.id) ? { ...p, status: "rejected", updatedAt: now } : p));
      graphVersion += 1;
      return opened();
    },
    proposal_request_changes: ({ proposalId, comment, path }) => {
      let updated: ProposalSummary | null = null;
      mockProposals = mockProposals.map((p) => {
        if (p.id !== proposalId) {
          return p;
        }
        updated = {
          ...p,
          status: "changesRequested",
          updatedAt: now,
          comments: [
            ...p.comments,
            { id: `c-${p.comments.length + 1}`, author: "Max", text: comment, path: path ?? null, time: now },
          ],
        };
        return updated;
      });
      if (!updated) {
        throw `Unknown proposal ${proposalId}`;
      }
      return updated;
    },
    pr_url: ({ branch }) => `https://github.com/Max/boat/pull/new/${branch}`,
    cache_stats: () => ({
      guidIndexFile: "D:/Work/boat/.git/gitgud/guid-index",
      guidIndexBytes: 1_400_000,
      metaFiles: 5_210,
      commitScans: 3,
      metaBlobs: 5_302,
      modelInfos: 12,
      commitGraphPath: "D:/Work/boat/.git/objects/info/commit-graphs",
      commitGraphBytes: 620_000,
      lfsObjectsPath: "D:/Work/boat/.git/lfs/objects",
      previewCachePath: "D:/Work/boat/.git/gitgud/cache",
      previewModels: 18,
      previewTextures: 64,
      previewGeometry: 22,
      previewBytes: 212_000_000,
    }),
    clear_cache: () => ({
      guidIndexFile: "D:/Work/boat/.git/gitgud/guid-index",
      guidIndexBytes: 0,
      metaFiles: 0,
      commitScans: 0,
      metaBlobs: 0,
      modelInfos: 0,
      commitGraphPath: "D:/Work/boat/.git/objects/info/commit-graphs",
      commitGraphBytes: null,
      lfsObjectsPath: "D:/Work/boat/.git/lfs/objects",
      previewCachePath: "D:/Work/boat/.git/gitgud/cache",
      previewModels: 0,
      previewTextures: 0,
      previewGeometry: 0,
      previewBytes: 0,
    }),
    lfs_cache: ({ prune }) =>
      prune
        ? { objectCount: 2, totalBytes: 8_300_000, prunableCount: 0, prunableBytes: 0 }
        : { objectCount: 4, totalBytes: 12_500_000, prunableCount: 2, prunableBytes: 4_200_000 },
    lfs_fetch_object: () => true,
    ai_providers: () => ({ cliAvailable: ["claude"], configuredEnvKey: false }),
    ai_draft_commit_message: () => "Tune engine torque curve for rough waves",
    agent_setup: ({ target, withHooks }) => {
      const base =
        target === "claude"
          ? ".claude/skills/gitgud/SKILL.md"
          : target === "codex"
            ? ".codex/skills/gitgud/SKILL.md"
            : target === "cursor"
              ? ".cursor/rules/gitgud.mdc"
              : "GITGUD_AGENT.md";
      return target === "claude" && withHooks ? `${base} + .claude/settings.local.json` : base;
    },
    stale_origin_commits: () => ["4592a21000000000000000000000000000000000"],
    refresh_index: () => opened(),
    repo_config_health: () => ({
      configBytes: 1200,
      staleLfsVerifyEntries: 0,
      bitbucketLfsHost: null,
      bitbucketAccessConfigured: false,
      manyFilesEnabled: false,
      fsmonitorEnabled: false,
      untrackedCacheEnabled: false,
      indexVersion: 2,
    }),
    fix_repo_config: ({ fix }) => ({
      configBytes: 1200,
      staleLfsVerifyEntries: 0,
      bitbucketLfsHost: null,
      bitbucketAccessConfigured: false,
      manyFilesEnabled: fix.kind === "optimize" ? (fix.manyFiles ?? false) : false,
      fsmonitorEnabled: fix.kind === "optimize" ? (fix.fsmonitor ?? false) : false,
      untrackedCacheEnabled: fix.kind === "optimize" ? (fix.manyFiles ?? false) : false,
      indexVersion: fix.kind === "optimize" && fix.manyFiles ? 4 : 2,
    }),
    recent_timings: () => [
      { op: "status", elapsedMs: 14, at: now - 10 },
      { op: "graph_rows", elapsedMs: 6, at: now - 20 },
      { op: "open", elapsedMs: 42, at: now - 60 },
    ],
    propose_from_worktree: ({ worktreePath, message, why, agent }) => {
      const created: ProposalSummary = {
        id: `p-wt-${mockProposals.length + 1}`,
        commitId: "e".repeat(40),
        shortCommit: "eeeeeee",
        baseId: "95e25c8000000000000000000000000000000000",
        message,
        why: why ?? `Imported from ${worktreePath}`,
        agent: agent ?? "worktree",
        status: "pending",
        createdAt: now,
        updatedAt: now,
        files: ["Assets/Scripts/Boat/Steering.cs"],
        riskFlags: [],
        comments: [],
        headMoved: false,
      };
      mockProposals = [created, ...mockProposals];
      graphVersion += 1;
      return created;
    },
    open_external_url: () => null,
    update_check: ({ manual, channel, older }) =>
      manual
        ? {
            version: older ? "0.9.1" : channel === "dev" ? "0.9.2-dev.360" : "9.9.9",
            current: APP_VERSION,
            notes: channel === "dev" ? "- Fake dev build from the mock backend" : "A fake release from the mock backend.",
            portable: false,
            page: "https://github.com/HappyRave/gitgud/releases",
            channel,
            older,
          }
        : null,
    update_channels: () => ({
      release: { version: "0.9.1", date: Date.UTC(2026, 11, 11) / 1000, notes: null, error: null },
      dev: { version: "0.9.2-dev.360", date: Date.UTC(2026, 11, 14) / 1000, notes: null, error: null },
      portable: false,
    }),
    update_install: () => new Promise(() => {}),
    library_load: () => mockLib,
    library_reveal: () => null,
    library_find_repos: () => ({
      places: ["Documents\\Projects", "Documents\\GitHub", "Sourcetree"],
      repos: [
        { name: "boat", path: "C:\\Users\\max\\Documents\\Projects\\boat", shown: "Documents\\Projects\\boat" },
        { name: "hyperdash", path: "C:\\Users\\max\\Documents\\GitHub\\hyperdash", shown: "Documents\\GitHub\\hyperdash" },
        { name: "mission-z-2", path: "D:\\Work\\mission-z-2", shown: "D:\\Work\\mission-z-2" },
        { name: "old-jam", path: "C:\\Users\\max\\Documents\\Projects\\old-jam", shown: "Documents\\Projects\\old-jam" },
        { name: "playfield", path: "D:\\Work\\playfield", shown: "D:\\Work\\playfield" },
      ],
    }),
    library_summaries: () => mockLib.repos.map((r) => r.cached!).filter(Boolean),
    library_mutate: ({ op }) => {
      switch (op.kind) {
        case "addRepos":
          for (const e of op.entries) {
            mockLib = {
              ...mockLib,
              repos: [
                ...mockLib.repos,
                {
                  id: `r-${Date.now()}`,
                  name: e.name ?? e.path.split(/[\\/]/).pop() ?? e.path,
                  path: e.path,
                  folderId: null,
                  pinned: false,
                  order: mockLib.repos.length,
                  lastOpened: null,
                  cached: null,
                },
              ],
              undoAction: "Add repository",
            };
          }
          return mockLib;
        case "removeRepo":
          mockLib = { ...mockLib, repos: mockLib.repos.filter((r) => r.id !== op.id), undoAction: "Remove repository" };
          return mockLib;
        case "locateRepo":
          mockLib = {
            ...mockLib,
            repos: mockLib.repos.map((r) => (r.id === op.id ? { ...r, path: op.newPath } : r)),
            undoAction: "Locate repository",
          };
          return mockLib;
        case "moveRepo":
          mockLib = {
            ...mockLib,
            repos: mockLib.repos.map((r) => (r.id === op.id ? { ...r, folderId: op.folderId ?? null, order: op.order } : r)),
            undoAction: "Move repository",
          };
          return mockLib;
        case "pinRepo":
          mockLib = {
            ...mockLib,
            repos: mockLib.repos.map((r) => (r.id === op.id ? { ...r, pinned: op.pinned } : r)),
            undoAction: op.pinned ? "Pin" : "Unpin",
          };
          return mockLib;
        case "createFolder":
          mockLib = {
            ...mockLib,
            folders: [...mockLib.folders, { id: `f-${Date.now()}`, name: op.name, parentId: op.parentId ?? null, order: mockLib.folders.length }],
            undoAction: `Create folder ${op.name}`,
          };
          return mockLib;
        case "renameFolder":
          mockLib = {
            ...mockLib,
            folders: mockLib.folders.map((f) => (f.id === op.id ? { ...f, name: op.name } : f)),
            undoAction: `Rename folder`,
          };
          return mockLib;
        case "deleteFolder":
          mockLib = { ...mockLib, folders: mockLib.folders.filter((f) => f.id !== op.id), undoAction: "Delete folder" };
          return mockLib;
        case "moveFolder":
          mockLib = {
            ...mockLib,
            folders: mockLib.folders.map((f) => (f.id === op.id ? { ...f, parentId: op.parentId ?? null, order: op.order } : f)),
            undoAction: "Move folder",
          };
          return mockLib;
        case "applyScan":
          mockLib = { ...mockLib, repos: mockLib.repos.filter((r) => !op.removeIds.includes(r.id)), undoAction: "Rescan" };
          return mockLib;
        case "undo":
        case "redo":
          return mockLib;
      }
    },
    library_save_tabs: ({ tabs }) => {
      mockLib = { ...mockLib, tabs: { openPaths: tabs.openPaths, activePath: tabs.activePath ?? null } };
      return null;
    },
    library_scan: ({ target }) => {
      if (target.kind === "folder") {
        return {
          root: target.root,
          totalFound: 1,
          elapsedMs: 12,
          groups: [
            {
              dir: target.root,
              suggestedFolder: "Projects",
              repos: [{ name: "sample-game", path: `${target.root}/sample-game`, alreadyInLibrary: false }],
            },
          ],
          gone: [],
        };
      }
      const inFolder = mockLib.repos.filter((r) => r.folderId === target.folderId);
      return {
        root: "C:/Work",
        totalFound: 1,
        elapsedMs: 9,
        groups: [
          {
            dir: "C:/Work",
            suggestedFolder: mockLib.folders.find((f) => f.id === target.folderId)?.name ?? "Work",
            repos: [{ name: "new-jam", path: "C:/Work/new-jam", alreadyInLibrary: false }],
          },
        ],
        gone: inFolder.slice(0, 1).map((r) => ({ id: r.id, name: r.name, path: r.path })),
      };
    },
    launch_tools: () => ({ windowsTerminal: true, gitBash: true, vsCode: true, rider: false, visualStudio: true }),
    launch_in_repo: ({ target }) => {
      if (target.kind === "editor" && target.editor.kind === "rider") {
        throw "Rider isn't installed; pick another editor in Settings › Tools";
      }
      return null;
    },
    compare: ({ a, b, mode }) => {
      const merged = b.kind === "rev" && b.rev === "hotfix/buoyancy" && mode === "brings";
      const files = merged
        ? []
        : [
            { path: "Assets/Prefabs/ReplayCameras.prefab", change: "modified" as const },
            { path: "Assets/Scripts/Camera/ClearShot.cs", change: "added" as const },
            { path: "Assets/Scripts/Boat/Engine.cs", change: "modified" as const },
            { path: "Assets/Scripts/Boat/Buoyancy.cs", change: "deleted" as const },
            { path: "Assets/Art/Trees/Maps/TreeBillBoards_albedo.png", change: "modified" as const },
            { path: "Assets/scenes/_levels/level_Island.unity", change: "modified" as const },
            ...(mode === "snapshot" ? [{ path: "ProjectSettings/TagManager.asset", change: "modified" as const }] : []),
          ];
      const commit = (i: number, subject: string, author: string) => ({
        id: `${i}`.padStart(40, "c"),
        shortId: `${i}`.padStart(7, "c"),
        subject,
        author,
        time: now - i * 3600,
      });
      return {
        a: "a".repeat(40),
        b: "b".repeat(40),
        base: "c".repeat(40),
        mode: a.kind === "worktree" ? "snapshot" : mode,
        from: mode === "brings" ? "c".repeat(40) : "a".repeat(40),
        onlyA: { count: 1, commits: [commit(9, "Tune foam shader falloff", "Lea")] },
        onlyB: merged
          ? { count: 0, commits: [] }
          : {
              count: 3,
              commits: [
                commit(1, "Raise ClearShot camera rig", "Max"),
                commit(2, "Move blimp camera right", "Lea"),
                commit(3, "WIP engine thrust tweak", "Max"),
              ],
            },
        files,
      };
    },
    take_version: () => opened(),
    overlap_main_check: ({ set }) => set ?? true,
    notify: () => null,
    lfs_partial_plan: ({ state }) => mockLfsPlan(state ? normPartial(state) : mockLfsState ?? MOCK_LFS_BUILD),
    lfs_partial_apply: async ({ state }) => {
      await sleep(600);
      const next = state ? normPartial(state) : null;
      mockLfsState = next;
      const plan = mockLfsPlan(next ?? MOCK_LFS_BUILD);
      mockLfsDisk = new Set(plan.files.filter((f) => !next || f.part !== "cloud").map((f) => f.path));
      return mockLfsPlan(next ?? MOCK_LFS_BUILD);
    },
    lfs_partial_update: async ({ state, limit }) => {
      mockLfsState = state ? normPartial(state) : mockLfsState;
      const before = mockLfsPlan(mockLfsState ?? MOCK_LFS_BUILD);
      const newPacks = before.packs.filter((p) => p.new).map((p) => p.path);
      if (limit != null && before.toDownload.bytes > limit) {
        return { downloaded: share(0), waiting: before.toDownload, newPacks, plan: before };
      }
      await sleep(before.toDownload.files ? 1200 : 150);
      before.files.filter((f) => f.part !== "cloud").forEach((f) => mockLfsDisk.add(f.path));
      return { downloaded: before.toDownload, waiting: share(0), newPacks, plan: mockLfsPlan(mockLfsState ?? MOCK_LFS_BUILD) };
    },
    lfs_follow_scene: ({ id, scene }) =>
      handlers.lfs_partial_update!({ id, state: withScene(mockLfsState ?? MOCK_LFS_BUILD, scene, true), limit: null }),
    lfs_partial_save_seen: ({ seen }) => {
      if (mockLfsState) {
        const next = [...mockLfsState.seen];
        for (const p of seen) {
          if (!next.includes(p)) {
            next.push(p);
          }
        }
        mockLfsState = { ...mockLfsState, seen: next };
      }
      return null;
    },
    clone_repo: ({ dest }) => dest,
    cancel_clone: () => true,
    remote_repos: ({ host, login }) => {
      if (host === "github" && login === "saved") {
        return { host, access: "signedOut", account: null, repos: [] };
      }
      const owner = host === "github" ? "max" : "j2studio";
      const names = host === "github" ? ["boat", "dotfiles", "gitgud"] : ["3d-parts", "playfield", "hyperdash", "mission-z-2", "tablet-the-vex"];
      const repos = names.map((name, i) => ({
        fullName: `${owner}/${name}`,
        httpsUrl: host === "github" ? `https://github.com/${owner}/${name}.git` : `https://max-j2@bitbucket.org/${owner}/${name}.git`,
        sshUrl: host === "github" ? `git@github.com:${owner}/${name}.git` : `git@bitbucket.org:${owner}/${name}.git`,
        description: name === "playfield" ? "Arcade playfield" : "",
        private: name !== "dotfiles",
        updated: new Date(Date.now() - (i + 1) * 86_400_000 * (host === "github" ? 3 : 1)).toISOString(),
      }));
      return { host, access: "listed", account: host === "github" ? "max" : "max-j2", repos };
    },
    fetch_many: () => mockLib.repos.map((r) => r.cached!).filter(Boolean),
    warm_textures: () => null,
    model_info: () => ({ kind: "fbx", key: null, materials: [], remaps: {}, scale: 1, scene: null, fromDisk: 0 }),
    unity_asset_info: () => ({ binary: false, classId: 1, size: 0, objects: 1 }),
    open_version: ({ path }) => path,
    font_info: () => ({
      format: "TrueType",
      faces: 1,
      family: null,
      style: null,
      version: null,
      weight: 400,
      italic: false,
      unitsPerEm: 1000,
      ascender: 800,
      descender: -200,
      lineGap: 0,
      xHeight: null,
      capHeight: null,
      glyphCount: 0,
      axes: [],
      codepoints: [],
      outlines: [],
    }),
    material_view: ({ path }) => ({
      material: {
        name: path,
        path,
        shader: "Standard",
        approximated: false,
        unlit: false,
        transparent: false,
        color: [1, 1, 1, 1],
        baseMap: null,
        normalMap: null,
        baseMapKey: null,
        normalMapKey: null,
        tiling: [1, 1],
        offset: [0, 0],
        metallic: 0,
        smoothness: 0.5,
        missing: false,
        textures: [],
        baseProperty: null,
        baseCandidates: [],
      },
      properties: [],
      keywords: [],
      renderQueue: null,
    }),
    audio_info: () => ({
      format: "WAV",
      codec: "pcm",
      sampleRate: 44100,
      channels: 2,
      bitsPerSample: 16,
      frames: 0,
      duration: 0,
      peakDbfs: null,
      loudnessLufs: null,
      peaks: [],
    }),
    data_tables: () => ({ kind: "CSV", compared: false, tables: [] }),
    video_info: () => ({
      codec: "h264",
      width: 1280,
      height: 720,
      duration: 0,
      fps: 30,
      frames: 0,
      bitrate: null,
      audioCodec: null,
    }),
    sprite_sheet: () => ({ mode: "none", before: null, after: [], changes: [] }),
    clip_curves: ({ path }) => ({
      name: path,
      duration: 0,
      looping: false,
      sampleRate: 60,
      tracks: [],
      flipbooks: [],
      keysBefore: null,
      keysAfter: 0,
      beforeError: null,
    }),
    asset_users: () => [],
    "plugin:dialog|open": () => null,
    "plugin:window|set_title": () => null,
    "plugin:window|is_maximized": () => false,
    "plugin:window|minimize": () => null,
    "plugin:window|toggle_maximize": () => null,
    "plugin:window|close": () => null,
  };

  mockIPC(
    (cmd, args) => {
      const handler = handlers[cmd as keyof Commands] as ((a: unknown) => unknown) | undefined;
      if (!handler) {
        throw new Error(`mock: no handler for ${cmd}`);
      }
      return handler(args);
    },
    { shouldMockEvents: true },
  );
}

const MOCK_LOCKS: LfsLock[] = [
  { id: "101", path: "Assets/Art/Terrain.psd", owner: "Max", lockedAt: "2026-11-22T12:00:00Z", ours: true },
];

const mockOverlaps = (now: number): OverlapFile[] => [
  {
    path: "Assets/Art/Trees/Maps/TreeBillBoards_albedo.png",
    risk: "wontMerge",
    on: "origin/main",
    trunk: false,
    authors: ["JG"],
    commits: 2,
    newest: now - 40 * 60,
    newestCommit: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
    dirty: true,
  },
  {
    path: "Assets/Scripts/Boat/Engine.cs",
    risk: "mayConflict",
    on: "origin/main",
    trunk: false,
    authors: ["Jean Paul", "MM"],
    commits: 3,
    newest: now - 2 * 3600,
    newestCommit: "b1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
    dirty: true,
  },
];

// R10 / R18 partial LFS: mission-z-2's measured packs (2026-12-05), as an example.
const GIB = 1024 ** 3;
const MOCK_LFS_BUILD: PartialState = { buildScenes: true, scenes: [], kept: [], off: [], lean: [], seen: [] };
let mockLfsState: PartialState | null = null;
/** The backend's R17-B6 limit. */
const MOCK_ASK_ABOVE = 500 * 2 ** 20;
const MZ = "Assets/SCENES/Mission Z II";
const MOCK_SCENES = {
  network: `${MZ} 0 - Network.unity`,
  offline: `${MZ} 1 - Offline.unity`,
  weapons: "Assets/DEBUG/DEV_Max/WeaponsTest/Scenes/Mission Z II 5 - Cemetery WeaponsTest.unity",
  fog: "Assets/DEBUG/DEV_Max/FogTest/Scenes/Mission Z II 5 - Cemetery FogTest.unity",
  sam: "Assets/DEBUG/DEV_Sam/Sam_TestRoom.unity",
};
/** Pack, then GiB its scenes use (by which), Unity always loads, its meshes, the rest; prefabs. */
const MOCK_PACKS: [string, [number, string[]], number, number, number, string[]][] = [
  ["Assets/EXTERNAL_PACKS/MissionZ1", [1.15, [MOCK_SCENES.network, MOCK_SCENES.offline]], 0, 0.41, 1.28, ["Barrel", "Crate", "Lamp"]],
  ["Assets/EXTERNAL_PACKS/_Manufactory", [0.06, [MOCK_SCENES.offline]], 0, 0.02, 1.75, ["Tank", "Pipe", "Valve"]],
  ["Assets/EXTERNAL_PACKS/74Creations", [0.08, [MOCK_SCENES.network]], 0, 0.01, 0.74, ["Rock_A", "Tree_B", "Rock_C"]],
  ["Assets/EXTERNAL_PACKS/Zombie_27", [0, []], 0, 0.77, 0.01, []],
  ["Assets/DEBUG/DEV_Lucas", [0.2, [MOCK_SCENES.sam]], 0, 0.02, 0.56, ["Crate", "Barrel", "Lamp"]],
  ["Assets/EXTERNAL_PACKS/MiningTrolleysPack", [0, []], 0, 0.02, 0.58, ["Trolley_01", "Locomotive", "Rails_Straight"]],
  ["Assets/SCENES/Mission Z II 5", [0.71, [MOCK_SCENES.weapons]], 0, 0, 0.12, []],
  ["Assets/Plugins/x64", [0, []], 0.51, 0, 0, []],
  ["Assets/EXTERNAL_PACKS/BitGem", [0, []], 0, 0.01, 0.45, ["Slime", "Bat", "Golem"]],
  ["Assets/Locale/HI", [0, []], 0, 0, 0.36, []],
];
const share = (bytes: number, files = 0) => ({ bytes: Math.round(bytes), files });
const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));
/** Every mock LFS file: path, bytes, scenes using it, always needed. */
const MOCK_LFS_FILES = MOCK_PACKS.flatMap(([pack, [used, users], always, meshes, rest]) => {
  const split = (gib: number, n: number, name: (i: number) => string, by: string[] = [], always = false) =>
    gib > 0 ? Array.from({ length: n }, (_, i) => ({ path: `${pack}/${name(i)}`, bytes: (gib * GIB) / n, users: by, always })) : [];
  return [
    ...split(used, 3, (i) => `Textures/Used_${i}.png`, users),
    ...split(always, 2, (i) => `native_${i}.dll`, [], true),
    ...split(meshes, 3, (i) => `Meshes/Model_${i}.fbx`),
    ...split(rest * 0.8, 4, (i) => `Textures/Tex_${i}.png`),
    ...split(rest * 0.2, 2, (i) => `Audio/Sound_${i}.wav`),
  ];
});
/** On disk now: everything until the repo is made partial. */
let mockLfsDisk = new Set(MOCK_LFS_FILES.map((f) => f.path));

const normPartial = (s: Commands["lfs_partial_plan"]["args"]["state"]): PartialState => ({
  buildScenes: s?.buildScenes ?? true,
  scenes: s?.scenes ?? [],
  off: s?.off ?? [],
  kept: s?.kept ?? [],
  lean: s?.lean ?? [],
  seen: s?.seen ?? [],
});

function mockLfsPlan(state: PartialState): LfsPlan {
  const partial = !!mockLfsState;
  const build = [MOCK_SCENES.network, MOCK_SCENES.offline, MOCK_SCENES.weapons];
  const edited = [MOCK_SCENES.fog];
  const candidates: [string, boolean][] = [
    ...build.map((s) => [s, true] as [string, boolean]),
    ...[...state.scenes, ...edited, MOCK_SCENES.sam].map((s) => [s, false] as [string, boolean]),
  ];
  const scenes: LfsPlan["scenes"] = [];
  for (const [path, isBuild] of candidates) {
    if (scenes.some((s) => s.path === path)) {
      continue;
    }
    const chosen = state.scenes.includes(path) || edited.includes(path);
    const on = !state.off.includes(path) && (isBuild ? state.buildScenes : chosen);
    scenes.push({ path, build: isBuild, on, edited: edited.includes(path), open: path === MOCK_SCENES.sam, alone: share(0) });
  }
  const on = new Set(scenes.filter((s) => s.on).map((s) => s.path));
  const under = (p: string, t: string) => p === t || p.startsWith(`${t}/`);
  const packs: LfsPlan["packs"] = MOCK_PACKS.map(([path, , , , , prefabs]) => ({
    path,
    level: state.kept.some((k) => under(path, k)) ? "all" : state.lean.includes(path) ? "lean" : "auto",
    total: share(0),
    parts: { scenes: share(0), always: share(0), kept: share(0), shapes: share(0), cloud: share(0) },
    onDisk: share(0),
    freeable: share(0),
    meshes: share(0),
    usedBy: [],
    new: path.endsWith("Zombie_27") && state.seen.length > 0 && !state.seen.includes(path),
    sandbox: path.includes("/DEBUG/"),
    prefabs: prefabs.map((p) => `${path}/Prefabs/${p}.prefab`),
  }));
  const files: LfsPlan["files"] = MOCK_LFS_FILES.map((f) => {
    const pack = MOCK_PACKS.findIndex(([p]) => f.path.startsWith(`${p}/`));
    const users = f.users.filter((u) => on.has(u));
    const part =
      users.length > 0
        ? "scenes"
        : f.always
          ? "always"
          : state.kept.some((k) => under(f.path, k))
            ? "kept"
            : f.path.endsWith(".fbx") && !state.lean.includes(MOCK_PACKS[pack][0])
              ? "shapes"
              : "cloud";
    for (const u of users) {
      if (!packs[pack].usedBy.includes(u)) {
        packs[pack].usedBy.push(u);
      }
    }
    for (const s of scenes) {
      if (f.users.includes(s.path) && f.users.filter((u) => u !== s.path && on.has(u)).length === 0) {
        s.alone.bytes += Math.round(f.bytes);
        s.alone.files++;
      }
    }
    return { path: f.path, bytes: Math.round(f.bytes), part, onDisk: mockLfsDisk.has(f.path), edited: false, pack };
  });
  const plan: LfsPlan = {
    partial,
    state,
    buildScenes: build,
    allScenes: [...build, MOCK_SCENES.fog, MOCK_SCENES.sam, "Assets/SCENES/Mission Z II 2 - Hospital.unity"],
    total: share(0),
    parts: { scenes: share(0), always: share(0), kept: share(0), shapes: share(0), cloud: share(0) },
    onDisk: share(0),
    freeable: share(0),
    toDownload: share(0),
    scenes,
    packs,
    files,
    missing: [],
    fetchedToRead: 0,
    unityOpen: false,
  };
  const add = (s: { bytes: number; files: number }, bytes: number) => {
    s.bytes += bytes;
    s.files++;
  };
  for (const f of files) {
    const p = packs[f.pack];
    add(plan.total, f.bytes);
    add(p.total, f.bytes);
    add(plan.parts[f.part], f.bytes);
    add(p.parts[f.part], f.bytes);
    if (f.path.endsWith(".fbx")) {
      add(p.meshes, f.bytes);
    }
    if (f.onDisk) {
      add(plan.onDisk, f.bytes);
      add(p.onDisk, f.bytes);
      if (f.part === "cloud") {
        add(plan.freeable, f.bytes);
        add(p.freeable, f.bytes);
      }
    } else if (f.part !== "cloud") {
      add(plan.toDownload, f.bytes);
    }
  }
  return plan;
}

function mergeRow(over: Partial<MergeRow> & Pick<MergeRow, "id" | "source" | "objectPath" | "component" | "property">): MergeRow {
  return {
    kind: "value",
    fileId: over.id.split("/")[0],
    base: null,
    yours: null,
    theirs: null,
    yoursRaw: null,
    theirsRaw: null,
    editable: false,
    yoursDetail: [],
    theirsDetail: [],
    ...over,
  };
}

const value = (base: string, yours: string, theirs: string) => ({
  base,
  yours,
  theirs,
  yoursRaw: ` ${yours}`,
  theirsRaw: ` ${theirs}`,
  editable: true,
});

/** R9's lab example: level_Island.unity, main vs miguel/lighting. */
const MOCK_PROPERTY_MERGE: Omit<PropertyMerge, "path"> = {
  yours: 4,
  theirs: 4,
  clashes: 3,
  objects: 2,
  rows: [
    mergeRow({ id: "1/m_Intensity", source: "clash", objectPath: "Island / Lighthouse", component: "Light", property: "m_Intensity", ...value("1.2", "1.6", "2.4") }),
    mergeRow({ id: "obj:yours:7", kind: "object", source: "clash", objectPath: "OldPier", component: "GameObject", property: "(object)", base: "1 object, 2 components", yours: "deleted", theirs: "kept, 1 change", theirsDetail: ["Light › m_Range: 12 → 18"] }),
    mergeRow({ id: "4/m_Children#order", kind: "order", source: "clash", objectPath: "Buoys", component: "Transform", property: "m_Children (order)", yours: "yours first", theirs: "theirs first", yoursDetail: ["Buoys / Buoy (1)", "Buoys / Buoy (4)", "Buoys / Buoy_Red"], theirsDetail: ["Buoys / Buoy (1)", "Buoys / Buoy_Red", "Buoys / Buoy (4)"] }),
    mergeRow({ id: "2/m_LocalPosition.y", source: "yours", objectPath: "Island", component: "Transform", property: "m_LocalPosition.y", ...value("0", "0.35", "0") }),
    mergeRow({ id: "3/m_Color.r", source: "theirs", objectPath: "Sun", component: "Light", property: "m_Color.r", ...value("1", "1", "0.85") }),
    mergeRow({ id: "3/m_Intensity", source: "theirs", objectPath: "Sun", component: "Light", property: "m_Intensity", ...value("1", "1", "1.35") }),
    mergeRow({ id: "5/spawnInterval", source: "yours", objectPath: "BoatSpawner", component: "SpawnController.cs", property: "spawnInterval", ...value("4", "3.5", "4") }),
    mergeRow({ id: "obj:yours:8", kind: "object", source: "yours", objectPath: "Buoys / Buoy (4)", component: "GameObject", property: "(object)", yours: "added: 1 object, 3 components" }),
    mergeRow({ id: "obj:theirs:9", kind: "object", source: "theirs", objectPath: "Buoys / Buoy_Red", component: "GameObject", property: "(object)", theirs: "added: 1 object, 3 components" }),
    mergeRow({ id: "6/m_Range", source: "theirs", objectPath: "Island / Lighthouse / Beam", component: "Light", property: "m_Range", ...value("40", "40", "55") }),
    mergeRow({ id: "10/m_Mass", source: "yours", objectPath: "Crane_01", component: "Rigidbody", property: "m_Mass", ...value("800", "1200", "800") }),
  ],
};
