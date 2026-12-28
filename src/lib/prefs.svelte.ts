import type { Editor, GraphOrder, Terminal } from "$lib/api";
import { CHANGES_VIEWS, type ChangesView } from "$lib/changes/rows";
import { BUILD_CHANNEL, type Channel } from "$lib/updates/version";
import { formatKey, type ViewMode, viewModes } from "$lib/viewers/route";

/** Sizes the interface is drawn at, in percent. */
export const TEXT_SIZES: readonly number[] = [90, 100, 110, 120, 130, 140, 150];

export const TERMINALS: readonly Terminal[] = ["windowsTerminal", "powerShell", "gitBash", "cmd"];
export type EditorChoice = Editor["kind"];
export const EDITORS: readonly EditorChoice[] = ["vsCode", "rider", "visualStudio", "custom"];

/** How often gitgud looks for a new release by itself. */
export type UpdateEvery = "never" | "startup" | "6h" | "1h" | "15m";
export const UPDATE_EVERIES: readonly UpdateEvery[] = ["never", "startup", "6h", "1h", "15m"];

export const CHANNELS: readonly Channel[] = ["release", "dev"];

export const GRAPH_ORDERS: readonly GraphOrder[] = ["date", "ancestor"];
export type CommitHistory = "global" | "repo";
export const COMMIT_HISTORIES: readonly CommitHistory[] = ["global", "repo"];

/** Largest texture side in 3D previews; 0 keeps textures at their native size. */
export type TextureMax = 0 | 4096 | 2048 | 1024;
export const TEXTURE_MAXES: readonly TextureMax[] = [0, 4096, 2048, 1024];
/** Max's pick, 2026-11-25. */
export const TEXTURE_MAX_DEFAULT: TextureMax = 1024;

/** The default for opening 3D automatically: Max's pick, 2026-11-24. */
export const AUTO_3D_DEFAULT = 2000;

export type DiffLayout = "auto" | "unified" | "split";
export type Density = "standard" | "compact";
export type ThemeMode = "system" | "light" | "dark";
export type ModelShading = "textured" | "changes";

export type StatName = "lang" | "cpu" | "ram" | "net" | "cache";
/** `plain` is the number without its trace or bar. */
export type StatMode = "trace" | "plain" | "hidden";
export const STAT_NAMES: readonly StatName[] = ["lang", "cpu", "ram", "net", "cache"];
const STAT_MODES: readonly StatMode[] = ["trace", "plain", "hidden"];

export interface PaneSizes {
  sidebarWidth: number | null;
  inspectorWidth: number | null;
  librarySidebarWidth: number | null;
  /** The Changes pane with its header; with the Staged pane it sets where the working copy's diff starts. */
  workingChangesHeight: number | null;
  workingStagedHeight: number | null;
  commitHeight: number | null;
  /** The commit / stash view's card and file list, above its diff. */
  commitListsHeight: number | null;
  conflictListWidth: number | null;
  /** The history's height when a narrow window stacks it over the inspector (R14). */
  stackHistoryHeight: number | null;
  /** The jobs drawer above the strip (Ctrl+J). */
  jobsHeight: number | null;
}

const DEFAULT_PANES: PaneSizes = {
  sidebarWidth: null,
  inspectorWidth: null,
  librarySidebarWidth: null,
  workingChangesHeight: null,
  workingStagedHeight: null,
  commitHeight: null,
  commitListsHeight: null,
  conflictListWidth: null,
  stackHistoryHeight: null,
  jobsHeight: null,
};

function readStorage(key: string): string | null {
  return typeof localStorage !== "undefined" ? localStorage.getItem(key) : null;
}

function writeStorage(key: string, value: string) {
  if (typeof localStorage !== "undefined") {
    localStorage.setItem(key, value);
  }
}

/** How one preference is kept: `read` takes what is stored, or null, and always answers with a usable value. */
interface Stored<T> {
  key: string;
  read: (raw: string | null) => T;
  write: (value: T) => string;
}

function choice<T extends string>(key: string, options: readonly T[], fallback: T): Stored<T> {
  return { key, read: (raw) => options.find((o) => o === raw) ?? fallback, write: String };
}

function flag(key: string, fallback: boolean): Stored<boolean> {
  return { key, read: (raw) => (fallback ? raw !== "0" : raw === "1"), write: (on) => (on ? "1" : "0") };
}

/** `tidy` turns any number into one the preference takes. */
function number<T extends number>(key: string, fallback: T, tidy: (n: number) => T): Stored<T> {
  return { key, read: (raw) => (raw === null ? fallback : tidy(Number(raw))), write: String };
}

function text<T extends string | null>(key: string, fallback: T): Stored<string | T> {
  return { key, read: (raw) => raw ?? fallback, write: String };
}

/** `read` takes the stored object, or an empty one for none or a broken one. */
function json<T>(key: string, read: (saved: Record<string, unknown>) => T): Stored<T> {
  return {
    key,
    read: (raw) => {
      try {
        return read(JSON.parse(raw ?? "{}") ?? {});
      } catch {
        return read({});
      }
    },
    write: JSON.stringify,
  };
}

const paneSize = (v: unknown) => (typeof v === "number" && Number.isFinite(v) && v > 0 ? Math.round(v) : null);
const textureMax = (n: number) => TEXTURE_MAXES.find((m) => m === n) ?? TEXTURE_MAX_DEFAULT;
const auto3d = (n: number) => (Number.isFinite(n) && n >= 0 ? Math.round(n) : AUTO_3D_DEFAULT);
const volume = (n: number) => (Number.isFinite(n) ? Math.min(1, Math.max(0, n)) : 0.8);

function readViews(saved: Record<string, unknown>): Record<string, ViewMode> {
  const known = (e: [string, unknown]): e is [string, ViewMode] => e[1] === "visual" || e[1] === "structure" || e[1] === "source";
  const views = Object.fromEntries(Object.entries(saved).filter(known));
  if (!views.prefab && readStorage("gitgud.model.view") === "source") {
    views.prefab = "structure";
  }
  return views;
}

const SPLIT_KEY = "gitgud.diff.split";
const diffLayout: Stored<DiffLayout> = {
  ...choice<DiffLayout>("gitgud.diff.layout", ["auto", "unified", "split"], "auto"),
  // Before there was a layout, only the split was kept.
  read: (raw) => (raw === "auto" || raw === "unified" || raw === "split" ? raw : readStorage(SPLIT_KEY) === "1" ? "split" : "auto"),
};

const STORED = {
  /** Diffs side by side instead of unified (Ctrl+D). */
  split: {
    ...flag(SPLIT_KEY, false),
    read: (raw: string | null) => {
      const layout = diffLayout.read(readStorage(diffLayout.key));
      return layout === "auto" ? raw === "1" : layout === "split";
    },
  },
  diffLayout,
  ignoreWhitespace: flag("gitgud.diff.ignoreWs", false),
  density: choice<Density>("gitgud.ui.density", ["standard", "compact"], "standard"),
  theme: choice<ThemeMode>("gitgud.ui.theme", ["system", "light", "dark"], "system"),
  textSize: number("gitgud.ui.textSize", 100, (n) => TEXT_SIZES.find((s) => s === n) ?? 100),
  panes: json("gitgud.ui.panes", (saved) => {
    const panes = { ...DEFAULT_PANES };
    for (const key of Object.keys(panes) as (keyof PaneSizes)[]) {
      panes[key] = paneSize(saved[key]);
    }
    return panes;
  }),
  /** The 3D viewer's last shading (R6: remembered). */
  modelShading: choice<ModelShading>("gitgud.model.shading", ["textured", "changes"], "textured"),
  /** Whether the 3D viewer was left playing (R6: remembered). */
  modelPlaying: flag("gitgud.model.playing", false),
  /** The view last chosen per file format: Visual, Structure or Source (R7: remembered per format). */
  views: json("gitgud.views", readViews),
  /** Choices inside a viewer (font Sample / All glyphs / Metrics…), per format (R7). */
  viewer: json("gitgud.viewer", (saved) =>
    Object.fromEntries(Object.entries(saved).filter((e): e is [string, string] => typeof e[1] === "string")),
  ),
  /** One volume for every sound and video, 0–1 (R7). */
  volume: number("gitgud.media.volume", 0.8, volume),
  /** Scenes and prefabs open in 3D by themselves up to this many objects; above it, on request. */
  auto3dLimit: number("gitgud.preview.auto3d", AUTO_3D_DEFAULT, auto3d),
  /** Textures in 3D previews are shrunk to this many px on their longer side; 0 = native. */
  textureMax: number("gitgud.preview.textureMax", TEXTURE_MAX_DEFAULT, textureMax),
  /** The release "Skip this version" was pressed for; the startup check stays quiet about it. */
  skippedUpdate: text("gitgud.update.skipped", null),
  /** Update checks: at startup, then on this interval (Max, 2026-12-01, default 6h). */
  updateEvery: choice("gitgud.update.every", UPDATE_EVERIES, "6h"),
  /** Where updates come from (R22): the build's own channel until one is picked. */
  updateChannel: choice<Channel>("gitgud.update.channel", CHANNELS, BUILD_CHANNEL),
  /** The build whose notes were last opened; a dev build's chip has a dot until then (R22 M1). */
  notesSeen: text("gitgud.whatsNew.seen", null),
  /** The version that ran last, to tell an update from a plain start. */
  lastRun: text("gitgud.lastRun", null),
  /** The overlap radar's heads-up also shows as a Windows notification while gitgud is in the background (R11: on by default). */
  overlapNotify: flag("gitgud.overlap.notify", true),
  /** The background fetch also downloads the LFS files your upstream needs (Max, 2026-12-01: on, with a setting to turn it off). */
  lfsPrefetch: flag("gitgud.fetch.lfs", true),
  /** "Open terminal here" (Max, 2026-11-26: a setting, default Windows Terminal). */
  terminal: choice("gitgud.tools.terminal", TERMINALS, "windowsTerminal"),
  /** "Open in editor" (Max, 2026-11-26: a setting, default VS Code). */
  editor: choice("gitgud.tools.editor", EDITORS, "vsCode"),
  /** The program for the "custom" editor. */
  editorProgram: text("gitgud.tools.editorProgram", ""),
  /** Commit graph row order, for every repo (Max, 2026-12-01: date by default, switched from the graph). */
  graphOrder: choice("gitgud.graph.order", GRAPH_ORDERS, "date"),
  /** Which sent messages Up / Down recall in the commit box (Max, 2026-12-03: global by default, per repo as a setting). */
  commitHistory: choice("gitgud.commit.historyScope", COMMIT_HISTORIES, "global"),
  /** Whether approving a proposal commits it right away (R24, Max 2026-12-28: off the first time, then remembered). */
  approveCommits: flag("gitgud.proposal.commit", false),
  /** The working copy's view, for every repo (R20, Max 2026-12-09: List | Tree | Ticks). */
  changesView: choice("gitgud.changes.view", CHANGES_VIEWS, "list"),
  /** How each stat of the strip's corner shows (R23 E3). */
  stats: json(
    "gitgud.ui.stats",
    (saved) =>
      Object.fromEntries(STAT_NAMES.map((name) => [name, STAT_MODES.find((m) => m === saved[name]) ?? "trace"])) as Record<
        StatName,
        StatMode
      >,
  ),
};

type Prefs = { [K in keyof typeof STORED]: ReturnType<(typeof STORED)[K]["read"]> };

/** App-wide view preferences, kept across launches. */
export const prefs: Prefs = $state(
  Object.fromEntries(Object.entries(STORED).map(([name, { key, read }]) => [name, read(readStorage(key))])) as Prefs,
);

function save(name: keyof Prefs) {
  const { key, write } = STORED[name] as Stored<unknown>;
  writeStorage(key, write(prefs[name]));
}

function set<K extends keyof Prefs>(name: K, value: Prefs[K]) {
  prefs[name] = value;
  save(name);
}

export const setStat = (name: StatName, mode: StatMode) => set("stats", { ...prefs.stats, [name]: mode });
export const setChangesView = (view: ChangesView) => set("changesView", view);
export const setApproveCommits = (on: boolean) => set("approveCommits", on);
export const setCommitHistory = (scope: CommitHistory) => set("commitHistory", scope);
export const setGraphOrderPref = (order: GraphOrder) => set("graphOrder", order);
export const setTerminal = (terminal: Terminal) => set("terminal", terminal);
export const setOverlapNotify = (on: boolean) => set("overlapNotify", on);
export const setLfsPrefetch = (on: boolean) => set("lfsPrefetch", on);
export const setUpdateEvery = (every: UpdateEvery) => set("updateEvery", every);
export const setSkippedUpdate = (version: string) => set("skippedUpdate", version);
export const setUpdateChannel = (channel: Channel) => set("updateChannel", channel);
export const setNotesSeen = (version: string) => set("notesSeen", version);
export const setLastRun = (version: string) => set("lastRun", version);
export const setTextureMax = (max: TextureMax) => set("textureMax", textureMax(max));
export const setAuto3dLimit = (limit: number) => set("auto3dLimit", auto3d(limit));
export const setVolume = (level: number) => set("volume", volume(level));
export const setModelShading = (shading: ModelShading) => set("modelShading", shading);
export const setModelPlaying = (playing: boolean) => set("modelPlaying", playing);
export const toggleIgnoreWhitespace = () => set("ignoreWhitespace", !prefs.ignoreWhitespace);
/** Only remembers it: `setTextSize` in $lib/textSize also draws at it. */
export const storeTextSize = (percent: number) => set("textSize", percent);

export function setEditor(editor: EditorChoice, program = prefs.editorProgram) {
  set("editor", editor);
  set("editorProgram", program);
}

/** The view `path` opens in: the one last chosen for its format, else its first. */
export function viewModeFor(path: string): ViewMode {
  const modes = viewModes(path);
  const saved = prefs.views[formatKey(path)];
  return saved && modes.includes(saved) ? saved : modes[0];
}

export function setViewMode(path: string, mode: ViewMode) {
  prefs.views[formatKey(path)] = mode;
  save("views");
}

/** The choice `name` last made in `path`'s viewer if it is still one of `options`, else the first. */
export function viewerChoice<T extends string>(path: string, name: string, options: readonly T[]): T {
  const saved = prefs.viewer[`${formatKey(path)}.${name}`];
  return options.find((o) => o === saved) ?? options[0];
}

export function setViewerChoice(path: string, name: string, value: string) {
  prefs.viewer[`${formatKey(path)}.${name}`] = value;
  save("viewer");
}

/** The texture property picked as the base map for materials using `shader`, if any. */
export function shaderBase(shader: string): string | null {
  return prefs.viewer[`shader:${shader}.base`] ?? null;
}

export function setShaderBase(shader: string, property: string) {
  prefs.viewer[`shader:${shader}.base`] = property;
  save("viewer");
}

let panesTimer: ReturnType<typeof setTimeout> | null = null;

function savePanes() {
  if (panesTimer === null) {
    return;
  }
  clearTimeout(panesTimer);
  panesTimer = null;
  save("panes");
}

/** Sets a pane size at once; saving waits until a splitter drag (a pointermove per frame) settles. */
export function setPaneSize(key: keyof PaneSizes, value: number | null) {
  prefs.panes[key] = paneSize(value);
  if (panesTimer !== null) {
    clearTimeout(panesTimer);
  }
  panesTimer = setTimeout(savePanes, 250);
}

if (typeof window !== "undefined") {
  window.addEventListener("pagehide", savePanes);
}

export function setDiffLayout(layout: DiffLayout) {
  set("diffLayout", layout);
  if (layout !== "auto") {
    set("split", layout === "split");
  }
}

export const toggleSplit = () => setDiffLayout(prefs.split ? "unified" : "split");

export function applyDensity(density: Density = prefs.density) {
  if (typeof document === "undefined") {
    return;
  }
  const root = document.documentElement;
  if (density === "compact") {
    root.dataset.density = "compact";
  } else {
    delete root.dataset.density;
  }
}

export function setDensity(density: Density) {
  set("density", density);
  applyDensity(density);
}

let themeQuery: MediaQueryList | null = null;

function resolveTheme(theme: ThemeMode): "light" | "dark" {
  if (theme === "light" || theme === "dark") {
    return theme;
  }
  if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
    return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }
  return "light";
}

function onSystemThemeChange() {
  if (typeof document !== "undefined" && prefs.theme === "system") {
    document.documentElement.dataset.theme = resolveTheme("system");
  }
}

export function applyTheme(theme: ThemeMode = prefs.theme) {
  if (typeof document === "undefined") {
    return;
  }
  document.documentElement.dataset.theme = resolveTheme(theme);
  if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
    if (theme === "system") {
      themeQuery ??= window.matchMedia("(prefers-color-scheme: dark)");
      themeQuery.removeEventListener("change", onSystemThemeChange);
      themeQuery.addEventListener("change", onSystemThemeChange);
    } else if (themeQuery) {
      themeQuery.removeEventListener("change", onSystemThemeChange);
    }
  }
}

export function setTheme(theme: ThemeMode) {
  set("theme", theme);
  applyTheme(theme);
}

applyTheme(prefs.theme);
applyDensity(prefs.density);
