import { emit } from "@tauri-apps/api/event";
import type {
  Change,
  Drift,
  Commands,
  Conflict,
  GitChoice,
  HistoryPlan,
  LfsLock,
  LfsPlan,
  LibrarySnapshot,
  MergeRow,
  MergeState,
  Opened,
  OpEntry,
  OverlapFile,
  PartialState,
  PlanCommit,
  PropertyMerge,
  ProposalSummary,
  RebaseState,
  RepoCache,
  RepoNews,
  Row,
  RowLayout,
  Status,
  TagInfo,
  UnreadableProposal,
} from "$lib/api";
import { agentEntries, mockChangeStats } from "./mockAgent";
import { MockJobs } from "./mockJobs";

export type MockHandlers = Partial<{
  [K in keyof Commands]: (args: Commands[K]["args"]) => Commands[K]["result"] | Promise<Commands[K]["result"]>;
}>;

export interface MockContext {
  now: number;
  jobs: MockJobs;
  manyTabs: number;
  rows: Row[];
  log: OpEntry[];
  plan: HistoryPlan;
  graphVersion: number;
  commitGraphBuilt: boolean;
  gitChoice: GitChoice;
  keeping: ReturnType<typeof setTimeout> | undefined;
  kept: boolean;
  stashed: boolean;
  status: Status;
  merge: MergeState | null;
  rebaseState: RebaseState | null;
  ghosts: { subject: string; tag: string }[];
  commitFiles: { path: string; change: Change }[];
  mockCaches: Map<string, RepoCache>;
  mockTags: TagInfo[];
  mockUnreadable: UnreadableProposal[];
  mockProposals: ProposalSummary[];
  mockLib: LibrarySnapshot;
  mockLfsState: PartialState | null;
  mockLfsDisk: Set<string>;
  opened: () => Opened;
  tell: (news: RepoNews) => void;
  keep: (id: number) => void;
  commitStats: () => ReturnType<typeof mockChangeStats>["staged"];
  moveSide: (paths: string[], toIndex: boolean) => void;
  previewRows: () => Row[];
  resolve: (path: string, how: string) => Opened;
  lfsPlan: (state: PartialState) => LfsPlan;
}

export const MOCK_LOCKS: LfsLock[] = [
  { id: "101", path: "Assets/Art/Terrain.psd", owner: "Max", lockedAt: "2026-11-22T12:00:00Z", ours: true },
];

export const mockOverlaps = (now: number): OverlapFile[] => [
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
export const MOCK_LFS_BUILD: PartialState = { buildScenes: true, scenes: [], kept: [], off: [], lean: [], seen: [] };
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
export const share = (bytes: number, files = 0) => ({ bytes: Math.round(bytes), files });
export const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));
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

export const normPartial = (s: Commands["lfs_partial_plan"]["args"]["state"]): PartialState => ({
  buildScenes: s?.buildScenes ?? true,
  scenes: s?.scenes ?? [],
  off: s?.off ?? [],
  kept: s?.kept ?? [],
  lean: s?.lean ?? [],
  seen: s?.seen ?? [],
});

function buildMockLfsPlan(state: PartialState, partial: boolean, disk: Set<string>): LfsPlan {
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
    cloudMeshes: share(0),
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
    return { path: f.path, bytes: Math.round(f.bytes), part, onDisk: disk.has(f.path), edited: false, pack };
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
    if (f.part === "cloud" && f.path.endsWith(".fbx")) {
      add(p.cloudMeshes, f.bytes);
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
export const MOCK_PROPERTY_MERGE: Omit<PropertyMerge, "path"> = {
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

/** `/?mock=outside`: commits and staging made outside gitgud, which undo can't get past. */
function mockLog(now: number, outside: boolean): OpEntry[] {
  const commits: Drift = {
    short: "84 commits since",
    title: "84 commits outside gitgud",
    reason: '84 commits were made outside gitgud after "Stage Assets/Scripts/Boat/Engine.cs".',
    time: now - 60,
    changes: ["Tune foam shader falloff", "Move blimp camera right", "Remove EmojiOne assets (#209)"].map((text, i) => ({
      commit: `${i}`.repeat(40),
      label: `${i}`.repeat(7),
      text,
    })),
    more: 81,
  };
  const staged: Drift = {
    short: "2 staged files changed",
    title: "2 staged files changed outside gitgud",
    reason: '2 staged files changed outside gitgud after "Discard Assets/Scripts/Boat/Old.cs".',
    time: null,
    changes: [
      { commit: null, label: "changed", text: "Assets/Scripts/Boat/Engine.cs" },
      { commit: null, label: "removed", text: "Assets/Shaders/Foam.shader" },
    ],
    more: 0,
  };
  const entry = (id: number, ago: number, action: string, paths: string[], movedHead: boolean, drift: Drift | null = null): OpEntry => ({
    id,
    time: now - ago,
    action,
    undone: false,
    paths,
    movedHead,
    drift: outside ? drift : null,
    reachable: !outside,
  });
  return [
    entry(4, 300, "Stage Assets/Scripts/Boat/Engine.cs", [], false, commits),
    entry(3, 900, "Discard Assets/Scripts/Boat/Old.cs", ["Assets/Scripts/Boat/Old.cs"], false, staged),
    entry(2, 1800, 'Commit "Raise ClearShot camera rig"', [], true),
    entry(1, 7200, "Pull origin/master", ["Assets/Scripts/Boat/Engine.cs", "Assets/Shaders/Foam.shader"], true),
  ];
}

export function createMockContext(scenario: string): MockContext {
  const now = Math.floor(Date.now() / 1000);
  const lane = (node: number, segments: RowLayout["segments"] = []): RowLayout => ({ node, segments, overflow: false });
  const through = (...lanes: number[]) => lanes.map((l) => ({ from: l, to: l, part: "through" as const }));
  const row = (id: string, subject: string, author: string, time: number, labels: Row["labels"], layout: RowLayout): Row => {
    const place = layout.node === 1 ? "elsewhere" : id === "c000039" ? "first" : "straight";
    const parentPlace = id === "c000038" ? "first" : "straight";
    return { id: id.padEnd(40, "0"), shortId: id, subject, author, time, labels, wip: false, place, parentPlace, after: null, faded: false, layout };
  };
  const rows: Row[] = [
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

  const planCommit = (r: Row, action: PlanCommit["action"] = "pick"): PlanCommit => ({
    id: r.id,
    shortId: r.shortId,
    subject: r.subject,
    message: r.subject,
    author: r.author,
    time: r.time,
    action,
  });

  const root = "C:/Users/Max/Documents/Projects/boat";
  let status: Status = {
    root,
    head: { kind: "branch", name: "master" },
    entries: [
      { path: "Assets/Scripts/Boat/Engine.cs", kind: "tracked", index: "modified", worktree: "modified" },
      { path: "Assets/Art/Trees/Maps/TreeBillBoards_albedo.png", kind: "tracked", index: null, worktree: "modified", lfs: true },
      { path: "Assets/Scripts/Boat/Buoyancy.cs", kind: "tracked", index: null, worktree: "deleted" },
      { path: "notes.txt", kind: "untracked", index: null, worktree: null },
    ],
  };
  const merge: MergeState | null =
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
        path: root,
        folderId: "f-arcade",
        pinned: true,
        order: 0,
        lastOpened: now - 120,
        cached: {
          path: root,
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
    commitFiles = agentEntries().map((e) => ({ path: e.path, change: e.worktree ?? e.index ?? "added" }));
  }

  const dashed = (segments: RowLayout["segments"]) => segments.map((s) => ({ ...s, stroke: "dashed" as const }));
  const tell = (news: RepoNews) => void emit("repo-news", news);

  const ctx: MockContext = {
    now,
    jobs: new MockJobs(),
    manyTabs,
    rows,
    log: mockLog(now, scenario === "outside"),
    plan: {
      branch: "feature/stack",
      base: rows[6].id,
      baseShort: rows[6].shortId,
      baseSubject: rows[6].subject,
      commits: [planCommit(rows[2]), planCommit(rows[3], "fixup"), planCommit(rows[5])],
      dependents: [],
      pushed: "origin/feature/stack",
    },
    graphVersion: 0,
    commitGraphBuilt: false,
    gitChoice: { mode: "auto" },
    keeping: undefined,
    kept: false,
    stashed: false,
    status,
    merge,
    rebaseState: null,
    ghosts: [],
    commitFiles,
    mockCaches: new Map<string, RepoCache>(),
    mockTags: [
      {
        name: "v0.4.2",
        target: "c000000000000000000000000000000000000000",
        shortTarget: "c000000",
        annotated: true,
        message: "Milestone 4 release candidate",
        time: now - 3600 * 24,
      },
    ],
    mockUnreadable: [],
    mockProposals: [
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
        staged: false,
      },
    ],
    mockLib,
    mockLfsState: null,
    mockLfsDisk: new Set(MOCK_LFS_FILES.map((f) => f.path)),
    opened: () => ({
      id: 1,
      root,
      rows: ctx.rows.length,
      graphVersion: ctx.graphVersion,
      graphOrder: "date",
      state: null,
      refsMoved: false,
    }),
    tell,
    keep: (id: number) => {
      const files = mockOverlaps(ctx.now);
      tell({ id, kind: "locks", locks: MOCK_LOCKS });
      tell({ id, kind: "overlap", overlap: { against: ["origin/main"], files }, fresh: ctx.kept ? [] : files.filter((f) => f.risk === "wontMerge") });
      if (ctx.mockLfsState) {
        const plan = ctx.lfsPlan(ctx.mockLfsState);
        const offers = plan.scenes.filter((s) => s.open && !s.on);
        tell({ id, kind: "follow", toDownload: plan.toDownload, ask: plan.toDownload.bytes > MOCK_ASK_ABOVE, offers, fresh: ctx.kept ? [] : offers });
      }
      ctx.kept = true;
    },
    commitStats: () =>
      mockChangeStats(ctx.commitFiles.map((f) => ({ path: f.path, kind: "tracked" as const, index: f.change, worktree: null }))).staged,
    moveSide: (paths: string[], toIndex: boolean) => {
      const set = new Set(paths);
      ctx.status = {
        ...ctx.status,
        entries: ctx.status.entries.map((e) => {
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
    },
    previewRows: () => [
      ctx.rows[0],
      ctx.rows[1],
      ...ctx.ghosts.map((g, i) => ({
        ...ctx.rows[2],
        id: "",
        shortId: "",
        author: "",
        labels: [],
        subject: g.subject,
        after: g.tag,
        layout: lane(1, [...through(0), ...dashed([...(i ? [{ from: 1, to: 1, part: "top" as const }] : []), { from: 1, to: 1, part: "bottom" }])]),
      })),
      ...[2, 3, 4, 5].map((i) =>
        i === 4
          ? { ...ctx.rows[i], layout: lane(0, [...dashed(through(1)), ...through(2), { from: 0, to: 0, part: "top" }, { from: 0, to: 0, part: "bottom" }]) }
          : { ...ctx.rows[i], faded: true, layout: lane(2, [...through(0), ...dashed(through(1)), ...(i > 2 ? [{ from: 2, to: 2, part: "top" as const, stroke: "faded" as const }] : []), { from: 2, to: 2, part: "bottom", stroke: "faded" }]) },
      ),
      { ...ctx.rows[6], layout: lane(0, [{ from: 0, to: 0, part: "top" }, ...dashed([{ from: 1, to: 0, part: "top" }]), { from: 2, to: 0, part: "top", stroke: "faded" }, { from: 0, to: 0, part: "bottom" }]) },
      ...ctx.rows.slice(7),
    ],
    resolve: (path: string, how: string) => {
      const mark = (c: Conflict) => (c.path === path ? { ...c, resolved: true, how } : c);
      if (ctx.merge) {
        const conflicts = ctx.merge.conflicts.map(mark);
        const lines = conflicts.map((c) => `- ${c.path}: ${c.how ?? "resolved"}`).join("\n");
        const git = ctx.merge.message.split("\n\nConflicts resolved:")[0];
        ctx.merge = { ...ctx.merge, conflicts, message: `${git}\n\nConflicts resolved:\n${lines}` };
      }
      if (ctx.rebaseState) {
        ctx.rebaseState = { ...ctx.rebaseState, conflicts: ctx.rebaseState.conflicts.map(mark) };
      }
      return ctx.opened();
    },
    lfsPlan: (state: PartialState) => buildMockLfsPlan(state, !!ctx.mockLfsState, ctx.mockLfsDisk),
  };
  return ctx;
}
