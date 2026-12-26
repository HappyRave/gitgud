import { describe, expect, it, vi } from "vitest";
import type { Followed, LfsPlan, Pack, PartialState } from "$lib/api";
import { Failure } from "$lib/failure";
import { mockCommands } from "$lib/test/ipc";
import { PartialDownloads } from "./downloads.svelte";

const STATE: PartialState = { buildScenes: true, scenes: [], kept: [], off: [], lean: [], seen: [] };
const NONE = { bytes: 0, files: 0 };
const PARTS = { scenes: NONE, always: NONE, kept: NONE, shapes: NONE, cloud: NONE };
const pack = (path: string): Pack => ({
  path,
  level: "auto",
  total: NONE,
  parts: PARTS,
  onDisk: NONE,
  freeable: NONE,
  cloudMeshes: NONE,
  usedBy: [],
  new: false,
  sandbox: false,
  prefabs: [],
});
const planOf = (state: PartialState, partial = true): LfsPlan => ({
  partial,
  state,
  buildScenes: [],
  allScenes: [],
  total: NONE,
  parts: PARTS,
  onDisk: NONE,
  freeable: NONE,
  toDownload: NONE,
  scenes: [],
  packs: [pack("A"), pack("B")],
  files: [],
  missing: [],
  fetchedToRead: 0,
  unityOpen: false,
});
const followed = (state: PartialState): Followed => ({ downloaded: NONE, waiting: NONE, newPacks: [], plan: planOf(state) });
const progress = { activity: <T>(_label: string, run: () => Promise<T>) => run(), runLfs: <T>(run: () => Promise<T>) => run() };

async function open(partial = true) {
  const sent: { state: PartialState; end: PromiseWithResolvers<Followed> }[] = [];
  let saved = STATE;
  const calls = mockCommands({
    lfs_partial_plan: ({ state }) => planOf((state as PartialState | null) ?? saved, partial),
    lfs_partial_update: ({ state }) => {
      saved = state as PartialState;
      const end = Promise.withResolvers<Followed>();
      sent.push({ state: saved, end });
      return end.promise;
    },
    lfs_partial_apply: ({ state }) => planOf((state as PartialState | null) ?? STATE, state !== null),
  });
  const lfs = new PartialDownloads(1, progress);
  await vi.waitFor(() => expect(lfs.planning).toBe(false));
  return { lfs, sent, calls };
}

describe("PartialDownloads", () => {
  it("sends the last choice made while a download runs, once it ends", async () => {
    const { lfs, sent } = await open();
    lfs.setLevel(pack("A"), "all");
    lfs.setLevel(pack("B"), "all");
    lfs.setLevel(pack("B"), "lean");
    expect(sent).toHaveLength(1);
    expect(lfs.working).toEqual({ label: "Downloading A…", pack: "A" });
    sent[0].end.resolve(followed(sent[0].state));
    await vi.waitFor(() => expect(sent).toHaveLength(2));
    expect(sent[1].state).toMatchObject({ kept: ["A"], lean: ["B"] });
    sent[1].end.resolve(followed(sent[1].state));
    await vi.waitFor(() => expect(lfs.working).toBeNull());
  });

  it("takes no choice while the whole repo downloads", async () => {
    const { lfs, sent } = await open();
    lfs.downloadScenes();
    expect(lfs.locked).toBe(true);
    lfs.setLevel(pack("A"), "all");
    expect(lfs.draft).toEqual(STATE);
    expect(sent).toHaveLength(1);
  });

  it("shows why a download failed, and what was saved", async () => {
    const { lfs, sent } = await open();
    lfs.setLevel(pack("A"), "all");
    sent[0].end.reject(new Failure("no space left"));
    await vi.waitFor(() => expect(lfs.plan?.state.kept).toEqual(["A"]));
    expect(lfs.error).toBe("no space left");
    expect(lfs.working).toBeNull();
  });

  it("only previews a repo that downloads everything, one plan for edits in a row", async () => {
    const { lfs, sent, calls } = await open(false);
    lfs.setLevel(pack("A"), "all");
    lfs.setLevel(pack("B"), "all");
    expect(lfs.planning).toBe(true);
    await vi.waitFor(() => expect(lfs.planning).toBe(false));
    expect(calls.filter((c) => c.cmd === "lfs_partial_plan")).toHaveLength(2);
    expect(lfs.plan?.state.kept).toEqual(["A", "B"]);
    expect(sent).toHaveLength(0);
    lfs.makePartial();
    await vi.waitFor(() => expect(lfs.partial).toBe(true));
  });

  it("drops what is on its way once stopped", async () => {
    const { lfs, sent } = await open();
    const before = lfs.plan;
    lfs.setLevel(pack("A"), "all");
    lfs.setLevel(pack("B"), "all");
    lfs.stop();
    sent[0].end.resolve(followed(sent[0].state));
    await Promise.resolve();
    await new Promise((r) => setTimeout(r));
    expect(lfs.plan).toBe(before);
    expect(sent).toHaveLength(1);
  });
});
