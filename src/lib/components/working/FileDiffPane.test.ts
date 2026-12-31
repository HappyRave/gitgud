import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { FileDiff } from "$lib/api";
import { prefs, setViewMode } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import FileDiffPane from "./FileDiffPane.svelte";

const diffOf = (text: string): FileDiff => ({
  path: "src/a.rs",
  binary: false,
  hunks: [{ oldStart: 1, oldLines: 0, newStart: 1, newLines: 1, lines: [{ kind: "added", old: null, new: 1, text }] }],
});

describe("FileDiffPane", () => {
  it("loads the text diff once, and again when whitespace is ignored", async () => {
    const load = vi.fn(async (ws: boolean) => diffOf(ws ? "ignoring ws" : "every byte"));
    render(FileDiffPane, { repoId: 1, path: "src/a.rs", version: "c1", load });

    expect(await screen.findByText("every byte")).toBeInTheDocument();
    prefs.ignoreWhitespace = true;
    expect(await screen.findByText("ignoring ws")).toBeInTheDocument();
    expect(load.mock.calls).toEqual([[false], [true]]);
    prefs.ignoreWhitespace = false;
  });

  it("keeps the shown diff up while a refresh of the same file loads", async () => {
    let stamp = 0;
    mockCommands({ file_stamp: () => String(stamp++) });
    let answer!: (d: FileDiff) => void;
    const later = new Promise<FileDiff>((r) => (answer = r));
    const load = vi.fn().mockResolvedValueOnce(diffOf("first")).mockReturnValue(later);
    const view = render(FileDiffPane, { repoId: 1, path: "src/a.rs", version: "unstaged", bust: 1, load });
    await screen.findByText("first");

    await view.rerender({ bust: 2 });
    await vi.waitFor(() => expect(load.mock.calls.length).toBeGreaterThan(1));
    expect(screen.getByText("first")).toBeInTheDocument();
    answer(diffOf("second"));
    expect(await screen.findByText("second")).toBeInTheDocument();
  });

  it("a refresh where the file moved but its diff didn't leaves the drawn lines alone", async () => {
    let stamp = 0;
    mockCommands({ file_stamp: () => String(stamp++) });
    const load = vi.fn(async () => diffOf("same"));
    const view = render(FileDiffPane, { repoId: 1, path: "src/a.rs", version: "unstaged", bust: 1, load });
    const line = await screen.findByText("same");

    await view.rerender({ bust: 2 });
    await vi.waitFor(() => expect(load).toHaveBeenCalledTimes(2));
    await new Promise((r) => setTimeout(r, 0));
    expect(line).toBeInTheDocument();
  });


  it("drops a slow answer for a file no longer shown", async () => {
    let answerOld!: (d: FileDiff) => void;
    const load = vi.fn().mockReturnValueOnce(new Promise<FileDiff>((r) => (answerOld = r))).mockResolvedValueOnce(diffOf("b.rs now"));
    const view = render(FileDiffPane, { repoId: 1, path: "src/a.rs", version: "c1", load });

    await view.rerender({ path: "src/b.rs" });
    expect(await screen.findByText("b.rs now")).toBeInTheDocument();
    answerOld(diffOf("a.rs late"));
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.queryByText("a.rs late")).not.toBeInTheDocument();
  });

  it("falls back to the text diff when the structural one can't be read, and says why", async () => {
    setViewMode("Assets/Hero.prefab", "structure");
    const loadUnity = vi.fn().mockRejectedValue("not Unity YAML");
    const load = vi.fn(async () => ({ ...diffOf("textual"), path: "Assets/Hero.prefab" }));
    render(FileDiffPane, { repoId: 1, path: "Assets/Hero.prefab", version: "c1", load, loadUnity });

    expect(await screen.findByText("textual")).toBeInTheDocument();
    expect(loadUnity).toHaveBeenCalledOnce();
    expect(screen.getByText("Structure can't be shown: not Unity YAML")).toBeInTheDocument();
  });

  it("shows the reason a diff can't be read", async () => {
    render(FileDiffPane, { repoId: 1, path: "src/a.rs", version: "c1", load: () => Promise.reject("bad object") });
    expect(await screen.findByRole("alert")).toHaveTextContent("bad object");
  });

  it("skips text diffing a prefab in Visual mode", async () => {
    setViewMode("Assets/Ship.prefab", "visual");
    mockCommands({
      unity_asset_info: () => ({ binary: false, objects: 1, size: 120, classId: 1 }),
      model_info: () => ({ kind: "prefab", key: null, materials: [], remaps: {}, scale: 1, scene: null, fromDisk: 0 }),
    });
    const load = vi.fn(async () => diffOf("should not run"));
    render(FileDiffPane, {
      repoId: 1,
      path: "Assets/Ship.prefab",
      version: "c1",
      after: { at: { at: "commit", commit: "c1" }, label: "c1" },
      load,
    });
    await new Promise((r) => setTimeout(r, 20));
    expect(load).not.toHaveBeenCalled();
  });

  it.each([
    ["Assets/Level.unity", "unity_asset_info"],
    ["Data/Boats.csv", "data_tables"],
    ["Assets/M/hull.mat", "unity_asset_info"],
  ])("offers to fetch %s when its LFS object isn't here", async (path, read) => {
    setViewMode(path, "visual");
    const oid = "a".repeat(64);
    const calls = mockCommands({
      [read]: () => Promise.reject({ kind: "notDownloaded", message: `${path}: LFS object (30 MB) isn't downloaded` }),
      lfs_fetch_object: () => true,
    });
    const load = vi.fn(async () => ({
      path,
      binary: true,
      hunks: [],
      binaryMeta: { before: null, after: { size: 30_000_000, lfs: true, hydrated: false, oid } },
    }));
    render(FileDiffPane, { repoId: 1, path, version: "c1", after: { at: { at: "commit", commit: "c1" }, label: "c1" }, load });

    await fireEvent.click(await screen.findByRole("button", { name: "Fetch LFS object" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "lfs_fetch_object")?.args).toMatchObject({ id: 1, oid, size: 30_000_000 }),
    );
    expect(load).toHaveBeenCalledOnce();
  });
});
