import { beforeEach, describe, expect, it, vi } from "vitest";

beforeEach(() => {
  localStorage.clear();
  vi.resetModules();
});

describe("remembered views", () => {
  it("opens each format in its first view, then the one last chosen for that format", async () => {
    const { setViewMode, viewModeFor } = await import("./prefs.svelte");
    expect(viewModeFor("A/Skiff.prefab")).toBe("visual");
    setViewMode("A/Skiff.prefab", "structure");
    expect(viewModeFor("B/Other.prefab")).toBe("structure");
    expect(viewModeFor("Meshes/Hull.asset")).toBe("visual");
    expect(JSON.parse(localStorage.getItem("gitgud.views")!)).toEqual({ prefab: "structure" });
  });

  it("ignores a remembered view the file doesn't offer", async () => {
    localStorage.setItem("gitgud.views", JSON.stringify({ fbx: "source", gltf: "nonsense" }));
    const { viewModeFor } = await import("./prefs.svelte");
    expect(viewModeFor("Boat.fbx")).toBe("visual");
    expect(viewModeFor("Boat.gltf")).toBe("visual");
  });

  it("carries R6's prefab Text choice over as Structure", async () => {
    localStorage.setItem("gitgud.model.view", "source");
    const { viewModeFor } = await import("./prefs.svelte");
    expect(viewModeFor("Skiff.prefab")).toBe("structure");
  });
});

type Module = typeof import("./prefs.svelte");
type Name = keyof Module["prefs"];

/** Each preference: what sets it, and the key and text it is stored as, which older builds read too. */
const KEPT: [name: Name, change: (m: Module) => void, value: unknown, key: string, stored: string][] = [
  ["split", (m) => m.toggleSplit(), true, "gitgud.diff.split", "1"],
  ["diffLayout", (m) => m.setDiffLayout("unified"), "unified", "gitgud.diff.layout", "unified"],
  ["ignoreWhitespace", (m) => m.toggleIgnoreWhitespace(), true, "gitgud.diff.ignoreWs", "1"],
  ["density", (m) => m.setDensity("compact"), "compact", "gitgud.ui.density", "compact"],
  ["theme", (m) => m.setTheme("dark"), "dark", "gitgud.ui.theme", "dark"],
  ["textSize", (m) => m.storeTextSize(120), 120, "gitgud.ui.textSize", "120"],
  ["modelShading", (m) => m.setModelShading("changes"), "changes", "gitgud.model.shading", "changes"],
  ["modelPlaying", (m) => m.setModelPlaying(true), true, "gitgud.model.playing", "1"],
  ["viewer", (m) => m.setViewerChoice("a.ttf", "view", "glyphs"), { "ttf.view": "glyphs" }, "gitgud.viewer", '{"ttf.view":"glyphs"}'],
  ["volume", (m) => m.setVolume(0.25), 0.25, "gitgud.media.volume", "0.25"],
  ["auto3dLimit", (m) => m.setAuto3dLimit(500), 500, "gitgud.preview.auto3d", "500"],
  ["textureMax", (m) => m.setTextureMax(0), 0, "gitgud.preview.textureMax", "0"],
  ["skippedUpdate", (m) => m.setSkippedUpdate("1.2.0"), "1.2.0", "gitgud.update.skipped", "1.2.0"],
  ["updateEvery", (m) => m.setUpdateEvery("never"), "never", "gitgud.update.every", "never"],
  ["updateChannel", (m) => m.setUpdateChannel("dev"), "dev", "gitgud.update.channel", "dev"],
  ["notesSeen", (m) => m.setNotesSeen("1.2.0"), "1.2.0", "gitgud.whatsNew.seen", "1.2.0"],
  ["lastRun", (m) => m.setLastRun("1.2.0"), "1.2.0", "gitgud.lastRun", "1.2.0"],
  ["overlapNotify", (m) => m.setOverlapNotify(false), false, "gitgud.overlap.notify", "0"],
  ["lfsPrefetch", (m) => m.setLfsPrefetch(false), false, "gitgud.fetch.lfs", "0"],
  ["terminal", (m) => m.setTerminal("cmd"), "cmd", "gitgud.tools.terminal", "cmd"],
  ["editor", (m) => m.setEditor("custom", "vim.exe"), "custom", "gitgud.tools.editor", "custom"],
  ["editorProgram", (m) => m.setEditor("custom", "vim.exe"), "vim.exe", "gitgud.tools.editorProgram", "vim.exe"],
  ["graphOrder", (m) => m.setGraphOrderPref("ancestor"), "ancestor", "gitgud.graph.order", "ancestor"],
  ["commitHistory", (m) => m.setCommitHistory("repo"), "repo", "gitgud.commit.historyScope", "repo"],
  ["changesView", (m) => m.setChangesView("tree"), "tree", "gitgud.changes.view", "tree"],
  [
    "stats",
    (m) => m.setStat("ram", "hidden"),
    { lang: "trace", cpu: "trace", ram: "hidden", net: "trace", cache: "trace" },
    "gitgud.ui.stats",
    '{"lang":"trace","cpu":"trace","ram":"hidden","net":"trace","cache":"trace"}',
  ],
];

describe("kept preferences", () => {
  it.each(KEPT)("keeps %s for the next start", async (name, change, value, key, stored) => {
    const first = await import("./prefs.svelte");
    expect(first.prefs[name]).not.toEqual(name === "diffLayout" ? "unified" : value);
    change(first);
    expect(first.prefs[name]).toEqual(value);
    expect(localStorage.getItem(key)).toBe(stored);

    vi.resetModules();
    const next = await import("./prefs.svelte");
    expect(next.prefs[name]).toEqual(value);
  });

  it("starts from the defaults when what is stored is broken", async () => {
    const { prefs: defaults } = await import("./prefs.svelte");
    const plain = JSON.stringify(defaults);
    for (const [, , , key] of KEPT.filter(([name]) => !["skippedUpdate", "notesSeen", "lastRun", "editorProgram"].includes(name))) {
      localStorage.setItem(key, "{nonsense");
    }
    localStorage.setItem("gitgud.ui.panes", "null");
    localStorage.setItem("gitgud.views", "[");
    vi.resetModules();
    const { prefs } = await import("./prefs.svelte");
    expect(JSON.stringify(prefs)).toBe(plain);
  });

  it("reads the split kept before there was a layout, and a split shown while the layout is automatic", async () => {
    localStorage.setItem("gitgud.diff.split", "1");
    const old = await import("./prefs.svelte");
    expect([old.prefs.diffLayout, old.prefs.split]).toEqual(["split", true]);

    localStorage.setItem("gitgud.diff.layout", "auto");
    vi.resetModules();
    const auto = await import("./prefs.svelte");
    expect([auto.prefs.diffLayout, auto.prefs.split]).toEqual(["auto", true]);
  });

  it("saves pane sizes once a drag settles, and at once when the window goes", async () => {
    vi.useFakeTimers();
    const { prefs, setPaneSize } = await import("./prefs.svelte");
    setPaneSize("sidebarWidth", 200.4);
    setPaneSize("sidebarWidth", 210.4);
    setPaneSize("jobsHeight", -5);
    expect(prefs.panes.sidebarWidth).toBe(210);
    expect(localStorage.getItem("gitgud.ui.panes")).toBeNull();
    vi.advanceTimersByTime(250);
    expect(JSON.parse(localStorage.getItem("gitgud.ui.panes")!)).toMatchObject({ sidebarWidth: 210, jobsHeight: null });

    setPaneSize("sidebarWidth", 220);
    window.dispatchEvent(new Event("pagehide"));
    expect(JSON.parse(localStorage.getItem("gitgud.ui.panes")!)).toMatchObject({ sidebarWidth: 220 });
  });
});
