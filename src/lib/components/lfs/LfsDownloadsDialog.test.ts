import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { Level, LfsPlan, Pack, PartialState, PlanFile } from "$lib/api";
import { Failure } from "$lib/failure";
import { mockCommands } from "$lib/test/ipc";
import LfsDownloadsDialog from "./LfsDownloadsDialog.svelte";

const GB = 1024 ** 3;
const share = (gb: number, files = 1) => ({ bytes: Math.round(gb * GB), files });
const none = () => ({ scenes: share(0, 0), always: share(0, 0), kept: share(0, 0), shapes: share(0, 0), cloud: share(0, 0) });
const BUILD: PartialState = { buildScenes: true, scenes: [], kept: [], off: [], lean: [], seen: [] };
const NETWORK = "Assets/SCENES/Network.unity";
const FOG = "Assets/DEBUG/DEV_Max/FogTest.unity";
const SAM = "Assets/DEBUG/DEV_Sam/Sam_TestRoom.unity";

function pack(path: string, level: Level, over: Partial<Pack> = {}): Pack {
  return {
    path,
    level,
    total: share(0),
    parts: none(),
    onDisk: share(0, 0),
    freeable: share(0, 0),
    cloudMeshes: share(0, 0),
    usedBy: [],
    new: false,
    sandbox: false,
    prefabs: [],
    ...over,
  };
}

/** Two packs: MissionZ1 (Network uses part of it, meshes, the rest in the cloud) and Zombie_27 (only meshes, new). */
function plan(state: PartialState, partial: boolean, opts: { onDisk?: "all" | "wanted"; unityOpen?: boolean } = {}): LfsPlan {
  const level = (p: string): Level => (state.kept.includes(p) ? "all" : state.lean.includes(p) ? "lean" : "auto");
  const mz = "Assets/EXTERNAL_PACKS/MissionZ1";
  const zb = "Assets/EXTERNAL_PACKS/Zombie_27";
  const networkOn = !state.off.includes(NETWORK);
  const files: PlanFile[] = [
    { path: `${mz}/Textures/Used.png`, bytes: 1.15 * GB, part: networkOn ? "scenes" : "cloud", onDisk: false, edited: false, pack: 0 },
    { path: `${mz}/Meshes/Barrel.fbx`, bytes: 0.41 * GB, part: level(mz) === "lean" ? "cloud" : level(mz) === "all" ? "kept" : "shapes", onDisk: false, edited: false, pack: 0 },
    { path: `${mz}/Textures/Rest.png`, bytes: 1.28 * GB, part: level(mz) === "all" ? "kept" : "cloud", onDisk: false, edited: false, pack: 0 },
    { path: `${zb}/Zombie.fbx`, bytes: 0.78 * GB, part: level(zb) === "lean" ? "cloud" : level(zb) === "all" ? "kept" : "shapes", onDisk: false, edited: false, pack: 1 },
  ];
  for (const f of files) {
    f.onDisk = opts.onDisk === "all" || (opts.onDisk === "wanted" && f.part !== "cloud") || (opts.onDisk === undefined && partial && f.path.endsWith("Zombie.fbx"));
  }
  const packs = [
    pack(mz, level(mz), { usedBy: networkOn ? [NETWORK] : [], prefabs: [`${mz}/Prefabs/Barrel.prefab`] }),
    pack(zb, level(zb), { new: partial && !state.seen.includes(zb) && state.seen.length > 0 }),
  ];
  const p: LfsPlan = {
    partial,
    state,
    buildScenes: [NETWORK],
    allScenes: [NETWORK, FOG, SAM, "Assets/SCENES/Hospital.unity"],
    total: share(0, 0),
    parts: none(),
    onDisk: share(0, 0),
    freeable: share(0, 0),
    toDownload: share(0, 0),
    scenes: [
      { path: NETWORK, build: true, on: networkOn, edited: false, open: false, alone: share(1.15) },
      { path: FOG, build: false, on: true, edited: true, open: false, alone: share(0.02) },
      { path: SAM, build: false, on: state.scenes.includes(SAM), edited: false, open: true, alone: share(0.2) },
    ],
    packs,
    files,
    missing: [],
    fetchedToRead: 0,
    unityOpen: opts.unityOpen ?? false,
  };
  const add = (s: { bytes: number; files: number }, b: number) => {
    s.bytes += b;
    s.files++;
  };
  for (const f of files) {
    const k = packs[f.pack];
    add(p.total, f.bytes);
    add(k.total, f.bytes);
    add(p.parts[f.part], f.bytes);
    add(k.parts[f.part], f.bytes);
    if (f.part === "cloud" && f.path.endsWith(".fbx")) {
      add(k.cloudMeshes, f.bytes);
    }
    if (f.onDisk) {
      add(p.onDisk, f.bytes);
      add(k.onDisk, f.bytes);
      if (f.part === "cloud") {
        add(p.freeable, f.bytes);
        add(k.freeable, f.bytes);
      }
    } else if (f.part !== "cloud") {
      add(p.toDownload, f.bytes);
    }
  }
  return p;
}

const norm = (s: { buildScenes?: boolean; scenes?: string[]; off?: string[]; kept?: string[]; lean?: string[]; seen?: string[] }): PartialState => ({
  buildScenes: s.buildScenes ?? true,
  scenes: s.scenes ?? [],
  off: s.off ?? [],
  kept: s.kept ?? [],
  lean: s.lean ?? [],
  seen: s.seen ?? [],
});

function setup(partial: boolean, opts: { onDisk?: "all" | "wanted"; unityOpen?: boolean; seen?: string[] } = {}) {
  const saved = { ...BUILD, seen: opts.seen ?? [] };
  const calls = mockCommands({
    lfs_partial_plan: ({ state }) => plan(state ? norm(state) : saved, partial, opts),
    lfs_partial_apply: ({ state }) => plan(state ? norm(state) : BUILD, !!state, { onDisk: state ? "wanted" : "all" }),
    lfs_partial_update: ({ state }) => {
      const next = state ? norm(state) : saved;
      const p = plan(next, true, opts);
      return { downloaded: p.toDownload, waiting: share(0, 0), newPacks: [], plan: plan(next, true, { ...opts, onDisk: "wanted" }) };
    },
    lfs_partial_save_seen: () => null,
    cancel_task: () => true,
  });
  const oncancel = vi.fn();
  render(LfsDownloadsDialog, { repoId: 1, repoName: "mission-z-2", oncancel });
  return { calls, oncancel };
}

const card = (name: string) => screen.getByRole("button", { name: `Open ${name}` });
const lastUpdate = (calls: { cmd: string; args: unknown }[]) => calls.filter((c) => c.cmd === "lfs_partial_update").at(-1)?.args;

describe("LfsDownloadsDialog (R18 D2, pack shelf)", () => {
  it("offers a whole repo to keep only what its scenes use", async () => {
    const { calls } = setup(false, { onDisk: "all" });
    expect(await screen.findByText("1.3 GB here isn't used by your scenes")).toBeInTheDocument();
    const summary = within(screen.getByRole("region", { name: "Summary" }));
    expect(summary.getByText("Not used by your scenes")).toBeInTheDocument();
    expect(summary.queryByText("In the cloud")).toBeNull();
    expect(summary.getByText(/^on this PC,.* used$/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Keep only what I use · free 1.3 GB" }));
    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "lfs_partial_apply")).toBe(true));
    expect(calls.find((c) => c.cmd === "lfs_partial_apply")!.args).toMatchObject({ id: 1, state: BUILD });
    expect(await screen.findByText(/stays in the cloud/)).toBeInTheDocument();
  });

  it("shows each pack with why it is here and what the next level does", async () => {
    setup(true);
    const mz = await screen.findByRole("button", { name: "Open MissionZ1" });
    expect(within(mz).getByText("Network uses 1.1 GB of it · shapes 420 MB")).toBeInTheDocument();
    expect(within(mz).getByText("+1.3 GB for All")).toBeInTheDocument();
    expect(within(mz).getByRole("radio", { name: "Auto" })).toHaveAttribute("aria-checked", "true");
    const zb = card("Zombie_27");
    expect(within(zb).getByText("Nothing uses it yet · its shapes are 799 MB")).toBeInTheDocument();
    expect(within(zb).getByText("Lean frees 799 MB")).toBeInTheDocument();
  });

  it("downloads a pack at once when raised to All", async () => {
    const { calls } = setup(true);
    await screen.findByRole("button", { name: "Open MissionZ1" });
    await fireEvent.click(within(card("MissionZ1")).getByRole("radio", { name: "All" }));
    await vi.waitFor(() =>
      expect(lastUpdate(calls)).toMatchObject({ id: 1, state: { kept: ["Assets/EXTERNAL_PACKS/MissionZ1"] }, limit: null }),
    );
    expect(calls.some((c) => c.cmd === "lfs_partial_apply")).toBe(false);
    await vi.waitFor(() => expect(within(card("MissionZ1")).getByRole("radio", { name: "All" })).toHaveAttribute("aria-checked", "true"));
  });

  it("gathers a lowered level into Free, which needs Unity closed", async () => {
    const { calls } = setup(true, { unityOpen: true });
    await screen.findByRole("button", { name: "Open Zombie_27" });
    await fireEvent.click(within(card("Zombie_27")).getByRole("radio", { name: "Lean" }));
    await vi.waitFor(() => expect(lastUpdate(calls)).toMatchObject({ state: { lean: ["Assets/EXTERNAL_PACKS/Zombie_27"] } }));
    expect(calls.some((c) => c.cmd === "lfs_partial_apply")).toBe(false);
  });

  it("frees what is on disk but no longer wanted", async () => {
    const { calls } = setup(true, { onDisk: "all" });
    const free = await screen.findByRole("button", { name: "Free 1.3 GB" });
    expect(screen.getByText(/MissionZ1 1\.3 GB/)).toBeInTheDocument();
    await fireEvent.click(free);
    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "lfs_partial_apply")!.args).toMatchObject({ state: BUILD }));
  });

  it("won't free while Unity has the project open", async () => {
    setup(true, { onDisk: "all", unityOpen: true });
    expect(await screen.findByRole("button", { name: "Free 1.3 GB" })).toBeDisabled();
    expect(screen.getByText(/Unity has mission-z-2 open: close it to free space/)).toBeInTheDocument();
  });

  it("switches a scene off and follows the one Unity has open", async () => {
    const { calls } = setup(true);
    await fireEvent.click(await screen.findByRole("switch", { name: "Follow Network" }));
    await vi.waitFor(() => expect(lastUpdate(calls)).toMatchObject({ state: { off: [NETWORK] } }));
    expect(screen.getByText("edited")).toBeInTheDocument();

    await fireEvent.click(await screen.findByRole("button", { name: /Open in Unity: Sam_TestRoom · follow\?/ }));
    await vi.waitFor(() => expect(lastUpdate(calls)).toMatchObject({ state: { scenes: [SAM] } }));
  });

  it("filters the shelf by status and by a file's name", async () => {
    setup(true, { seen: ["Assets/EXTERNAL_PACKS/MissionZ1"] });
    await screen.findByRole("button", { name: "Open MissionZ1" });
    await fireEvent.click(screen.getByRole("button", { name: "New 1" }));
    expect(screen.queryByRole("button", { name: "Open MissionZ1" })).toBeNull();
    expect(card("Zombie_27")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "All 2" }));
    await fireEvent.input(screen.getByLabelText("Find a pack, prop or file"), { target: { value: "barrel" } });
    expect(card("MissionZ1")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Open Zombie_27" })).toBeNull();
  });

  it("opens a card on its files and keeps a folder", async () => {
    const { calls } = setup(true);
    await fireEvent.click(await screen.findByRole("button", { name: "Open MissionZ1" }));
    const files = screen.getByRole("region", { name: "MissionZ1 files" });
    expect(within(files).getByText("Textures/")).toBeInTheDocument();
    await fireEvent.click(within(files).getByRole("button", { name: "Expand Assets/EXTERNAL_PACKS/MissionZ1/Textures" }));
    expect(within(files).getByText("Rest.png")).toBeInTheDocument();
    await fireEvent.click(within(files).getByRole("button", { name: "Keep Assets/EXTERNAL_PACKS/MissionZ1/Textures" }));
    await vi.waitFor(() => expect(lastUpdate(calls)).toMatchObject({ state: { kept: ["Assets/EXTERNAL_PACKS/MissionZ1/Textures"] } }));
    await fireEvent.click(within(files).getByRole("button", { name: "Back to the packs" }));
    expect(screen.queryByRole("region", { name: "MissionZ1 files" })).toBeNull();
  });

  it("remembers the packs it showed when it closes", async () => {
    const { calls, oncancel } = setup(true);
    await screen.findByRole("button", { name: "Open MissionZ1" });
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(oncancel).toHaveBeenCalled();
    expect(calls.filter((c) => c.cmd === "lfs_partial_save_seen").at(-1)?.args).toEqual({
      id: 1,
      seen: ["Assets/EXTERNAL_PACKS/MissionZ1", "Assets/EXTERNAL_PACKS/Zombie_27"],
    });
  });

  it("shows the saved choice after a cancelled download, so it can be taken back", async () => {
    const all = { ...BUILD, kept: ["Assets/EXTERNAL_PACKS/MissionZ1"] };
    let saved: PartialState = BUILD;
    const updates: unknown[] = [];
    mockCommands({
      lfs_partial_plan: ({ state }) => plan(state ? norm(state) : saved, true),
      lfs_partial_update: ({ state }) => {
        updates.push(state);
        saved = norm(state!);
        throw new Failure("cancelled", "cancelled");
      },
      lfs_partial_save_seen: () => null,
    });
    render(LfsDownloadsDialog, { repoId: 1, repoName: "mission-z-2", oncancel: vi.fn() });
    await screen.findByRole("button", { name: "Open MissionZ1" });
    await fireEvent.click(within(card("MissionZ1")).getByRole("radio", { name: "All" }));
    expect(updates).toHaveLength(1);
    await vi.waitFor(() => expect(within(card("MissionZ1")).getByRole("radio", { name: "All" })).toHaveAttribute("aria-checked", "true"));
    expect(saved).toMatchObject({ kept: all.kept });

    await fireEvent.click(within(card("MissionZ1")).getByRole("radio", { name: "Auto" }));
    await vi.waitFor(() => expect(updates).toHaveLength(2));
    expect(saved.kept).toEqual([]);
  });

  it("takes a level back while its download runs", async () => {
    const updates: PartialState[] = [];
    let finish = () => {};
    mockCommands({
      lfs_partial_plan: () => plan(BUILD, true),
      lfs_partial_update: async ({ state }) => {
        updates.push(norm(state!));
        await new Promise<void>((r) => (finish = r));
        return { downloaded: share(0, 0), waiting: share(0, 0), newPacks: [], plan: plan(norm(state!), true) };
      },
      lfs_partial_save_seen: () => null,
    });
    render(LfsDownloadsDialog, { repoId: 1, repoName: "mission-z-2", oncancel: vi.fn() });
    await screen.findByRole("button", { name: "Open MissionZ1" });
    await fireEvent.click(within(card("MissionZ1")).getByRole("radio", { name: "All" }));
    await fireEvent.click(within(card("MissionZ1")).getByRole("radio", { name: "Auto" }));
    finish();
    await vi.waitFor(() => expect(updates.map((s) => s.kept)).toEqual([["Assets/EXTERNAL_PACKS/MissionZ1"], []]));
    finish();
  });

  it("lets Close close the dialog while a download is running", async () => {
    mockCommands({
      lfs_partial_plan: () => plan(BUILD, true),
      lfs_partial_update: () => new Promise(() => {}),
      lfs_partial_save_seen: () => null,
    });
    const oncancel = vi.fn();
    render(LfsDownloadsDialog, { repoId: 1, repoName: "mission-z-2", oncancel });
    await fireEvent.click(await screen.findByRole("button", { name: /Download 1\.6 GB/ }));
    expect(screen.getByRole("button", { name: "Close" })).toBeEnabled();
    await fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(oncancel).toHaveBeenCalled();
  });
});
