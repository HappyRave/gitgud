import { describe, expect, it } from "vitest";
import type { LfsPlan, Pack, PartialState, PlanFile } from "$lib/api";
import {
  childrenOf,
  donut,
  freeing,
  gauge,
  levelHint,
  names,
  packName,
  raises,
  sceneChips,
  shelf,
  shortScene,
  stem,
  under,
  why,
  withKept,
  withLevel,
  withScene,
  withSeen,
  withoutScene,
} from "./partial";

const share = (bytes: number, files = 1) => ({ bytes, files });
const parts = (scenes = 0, always = 0, kept = 0, shapes = 0, cloud = 0) => ({
  scenes: share(scenes),
  always: share(always),
  kept: share(kept),
  shapes: share(shapes),
  cloud: share(cloud),
});
const STATE: PartialState = { buildScenes: true, scenes: [], kept: [], off: [], lean: [], seen: [] };
const fmt = (b: number) => `${b} B`;

function pack(over: Partial<Pack> = {}): Pack {
  return {
    path: "Assets/EXTERNAL_PACKS/BitGem",
    level: "auto",
    total: share(100),
    parts: parts(),
    onDisk: share(0),
    freeable: share(0),
    meshes: share(0),
    usedBy: [],
    new: false,
    sandbox: false,
    prefabs: [],
    ...over,
  };
}

function file(path: string, part: PlanFile["part"], bytes: number, packIndex = 0, onDisk = false): PlanFile {
  return { path, bytes, part, onDisk, edited: false, pack: packIndex };
}

function plan(over: Partial<LfsPlan> = {}): LfsPlan {
  return {
    partial: true,
    state: STATE,
    buildScenes: [],
    allScenes: [],
    total: share(100),
    parts: parts(40, 5, 5, 10, 40),
    onDisk: share(60),
    freeable: share(0),
    toDownload: share(0),
    scenes: [],
    packs: [pack()],
    files: [],
    missing: [],
    fetchedToRead: 0,
    unityOpen: false,
    ...over,
  };
}

describe("partial LFS levels and scenes (R18)", () => {
  it("sets a pack's level through kept and lean", () => {
    const all = withLevel({ ...STATE, lean: ["P"] }, "P", "all");
    expect(all).toMatchObject({ kept: ["P"], lean: [] });
    expect(withLevel(all, "P", "lean")).toMatchObject({ kept: [], lean: ["P"] });
    expect(withLevel(all, "P", "auto")).toMatchObject({ kept: [], lean: [] });
    expect(withLevel({ ...STATE, kept: ["Q"] }, "P", "all").kept).toEqual(["Q", "P"]);
    expect(raises("lean", "auto") && raises("auto", "all") && !raises("all", "lean")).toBe(true);
  });

  it("switches scenes off and on, and adds an offered one", () => {
    const off = withScene(STATE, "A.unity", false, true);
    expect(off.off).toEqual(["A.unity"]);
    expect(withScene(off, "A.unity", true, true)).toMatchObject({ off: [], scenes: [] });
    expect(withScene(STATE, "Sam.unity", true)).toMatchObject({ scenes: ["Sam.unity"], off: [] });
    expect(withScene({ ...STATE, buildScenes: false }, "B.unity", true, true).buildScenes).toBe(true);
    expect(withoutScene({ ...STATE, scenes: ["S"], off: ["S"] }, "S")).toMatchObject({ scenes: [], off: [] });
    expect(withKept(withKept(STATE, "F"), "F").kept).toEqual(["F"]);
  });

  it("records every pack as seen, once", () => {
    const p = plan({ packs: [pack({ path: "A" }), pack({ path: "B" })] });
    const seen = withSeen(STATE, p);
    expect(seen.seen).toEqual(["A", "B"]);
    expect(withSeen(seen, p)).toBe(seen);
  });

  it("splits offered scenes from the chips", () => {
    const scene = (path: string, on: boolean, open: boolean, build = false) => ({ path, build, on, edited: false, open, alone: share(1) });
    const { chips, offers } = sceneChips(
      plan({ scenes: [scene("Main", true, false, true), scene("Sam", false, true), scene("Old", false, false)] }),
    );
    expect(chips.map((s) => s.path)).toEqual(["Main", "Old"]);
    expect(offers.map((s) => s.path)).toEqual(["Sam"]);
  });

  it("offers nothing in a whole repo, nor a scene that brings nothing", () => {
    const sam = { path: "Sam", build: false, on: false, edited: false, open: true, alone: share(1) };
    const whole = sceneChips(plan({ partial: false, scenes: [sam] }));
    expect(whole).toEqual({ chips: [], offers: [] });
    const empty = sceneChips(plan({ scenes: [{ ...sam, alone: { bytes: 0, files: 0 } }] }));
    expect(empty).toEqual({ chips: [], offers: [] });
  });
});

describe("pack cards", () => {
  it("names a pack, a sandbox with its DEBUG parent, and a scene by its stem", () => {
    expect(packName(pack())).toBe("BitGem");
    expect(packName(pack({ path: "Assets/DEBUG/DEV_Lucas", sandbox: true }))).toBe("DEBUG/DEV_Lucas");
    expect(stem("Assets/SCENES/Mission Z II 0 - Network.unity")).toBe("Mission Z II 0 - Network");
    expect(names(["A", "B", "C", "D"])).toBe("A, B and 2 more");
    expect(names(["A", "B"])).toBe("A and B");
    expect(shortScene("Assets/SCENES/Mission Z II 0 - Network.unity")).toBe("Network");
    expect(shortScene("Assets/Test.unity")).toBe("Test");
  });

  it("says why a pack is here", () => {
    const used = pack({ usedBy: ["S/Network.unity", "S/Offline.unity"], parts: parts(1150, 0, 0, 400, 1290) });
    expect(why(used, fmt)).toBe("Network and Offline use 1150 B of it · shapes 400 B");
    expect(why(pack({ parts: parts(0, 0, 0, 791) }), fmt)).toBe("Nothing uses it yet · its shapes are 791 B");
    expect(why(pack({ sandbox: true }), fmt)).toBe("Nothing you follow uses it");
    expect(why(pack({ level: "all", parts: parts(0, 0, 50) }), fmt)).toBe("Kept whole");
  });

  it("hints what the next level costs or frees", () => {
    const files = [file("P/a.fbx", "cloud", 30), file("P/b.png", "cloud", 70)];
    const lean = plan({ packs: [pack({ level: "lean", parts: parts(0, 0, 0, 0, 100) })], files });
    expect(levelHint(lean, 0, fmt)).toBe("+30 B for Auto");
    expect(levelHint(plan({ packs: [pack({ parts: parts(10, 0, 0, 20, 70) })] }), 0, fmt)).toBe("+70 B for All");
    expect(levelHint(plan({ packs: [pack({ parts: parts(0, 0, 0, 90, 10) })] }), 0, fmt)).toBe("Lean frees 90 B");
    expect(levelHint(plan({ packs: [pack({ level: "all" })] }), 0, fmt)).toBe("kept whole");
  });

  it("draws a gauge in the five colours, cloud empty, freeable striped", () => {
    expect(gauge(parts(25, 0, 0, 25, 50), 100, 10)).toEqual([
      { part: "scenes", pct: 25 },
      { part: "shapes", pct: 25 },
      { part: "freeable", pct: 10 },
    ]);
    expect(donut(plan({ parts: parts(40, 10, 0, 10, 40) }), "#333")).toBe(
      "conic-gradient(var(--lfs-scenes) 0.00% 40.00%, var(--lfs-always) 40.00% 50.00%, var(--lfs-shapes) 50.00% 60.00%, #333 60.00% 100.00%)",
    );
  });

  it("filters the shelf by status and finds packs by a file inside", () => {
    const p = plan({
      packs: [
        pack({ path: "A", onDisk: share(50), total: share(100) }),
        pack({ path: "B", onDisk: share(0) }),
        pack({ path: "C", level: "all", onDisk: share(100), total: share(100), new: true }),
      ],
      files: [file("A/Trolley.fbx", "shapes", 1, 0), file("B/Zombie.fbx", "cloud", 1, 1)],
    });
    expect(shelf(p, "all", "")).toEqual([0, 1, 2]);
    expect(shelf(p, "partly", "")).toEqual([0]);
    expect(shelf(p, "cloud", "")).toEqual([1]);
    expect(shelf(p, "kept", "")).toEqual([2]);
    expect(shelf(p, "new", "")).toEqual([2]);
    expect(shelf(p, "all", "zomb")).toEqual([1]);
  });

  it("lists what Free gives back, biggest first", () => {
    const p = plan({
      packs: [pack({ path: "X/Small", freeable: share(5) }), pack({ path: "X/Big", freeable: share(50) }), pack({ path: "X/None" })],
    });
    expect(freeing(p)).toEqual([
      { name: "Big", bytes: 50 },
      { name: "Small", bytes: 5 },
    ]);
  });
});

describe("a pack's tree", () => {
  const files = [
    file("P/Tex/a.png", "scenes", 10, 0, true),
    file("P/Tex/b.png", "cloud", 30),
    file("P/Mesh.fbx", "shapes", 5, 0, true),
    file("P/Tex/Deep/c.png", "cloud", 1),
  ];

  it("lists folders first, biggest first, with their parts", () => {
    const top = childrenOf(files, "P");
    expect(top.map((n) => [n.name, n.folder, n.bytes, n.files])).toEqual([
      ["Tex", true, 41, 3],
      ["Mesh.fbx", false, 5, 1],
    ]);
    expect(top[0].parts.cloud.bytes).toBe(31);
    expect(top[0].onDiskBytes).toBe(10);
    expect(childrenOf(under(files, "P/Tex"), "P/Tex").map((n) => n.name)).toEqual(["Deep", "b.png", "a.png"]);
  });
});
