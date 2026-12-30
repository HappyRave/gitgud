import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { FileDiff, Side } from "$lib/api";
import { prefs } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import { mountLive } from "$lib/test/liveProps.svelte";
import { row, tableDiff } from "$lib/test/table";
import WorkingFileDiff from "./WorkingFileDiff.svelte";

const diff = (text: string): FileDiff => ({
  path: "f.txt",
  binary: false,
  hunks: [{ oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: [{ kind: "added", old: null, new: 1, text }] }],
});

function setup(props: { side?: Side; perHunk?: boolean; revision?: number } = {}) {
  let version = 0;
  let stamp = 0;
  // Every status read finds the file moved.
  const calls = mockCommands({ file_diff: () => diff(`version ${version++}`), file_stamp: () => String(stamp++) });
  const onhunk = vi.fn();
  const view = render(WorkingFileDiff, {
    repoId: 3,
    path: "f.txt",
    side: props.side ?? "unstaged",
    revision: props.revision ?? 0,
    perHunk: props.perHunk ?? true,
    onhunk,
  });
  return { calls, onhunk, view };
}

describe("WorkingFileDiff", () => {
  it("loads the diff for the file and side", async () => {
    const { calls } = setup({ side: "staged" });

    expect(await screen.findByText("version 0")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "file_diff")).toEqual({ cmd: "file_diff", args: { id: 3, target: { kind: "worktree", side: "staged" }, path: "f.txt" } });
    expect(screen.getByRole("region", { name: "Staged changes in f.txt" })).toBeInTheDocument();
  });

  it("offers Stage and Discard on unstaged hunks", async () => {
    const { onhunk } = setup();
    await screen.findByText("version 0");

    await fireEvent.click(screen.getByRole("button", { name: /^Stage hunk/ }));
    await fireEvent.click(screen.getByRole("button", { name: /^Discard hunk/ }));

    expect(onhunk.mock.calls.map(([action, hunk]) => [action, hunk.oldStart])).toEqual([
      ["stage", 1],
      ["discard", 1],
    ]);
  });

  it("offers only Unstage on staged hunks", async () => {
    const { onhunk } = setup({ side: "staged" });
    await screen.findByText("version 0");

    expect(screen.getAllByRole("button", { name: /hunk/ }).map((b) => b.textContent)).toEqual(["Unstage hunk U"]);
    await fireEvent.click(screen.getByRole("button", { name: /^Unstage hunk/ }));
    expect(onhunk).toHaveBeenCalledWith("unstage", expect.objectContaining({ oldStart: 1 }));
  });

  it("greys out hunk actions and line picks while whitespace is ignored, since git's hunks differ", async () => {
    prefs.ignoreWhitespace = true;
    try {
      const { onhunk, view } = setup();
      await screen.findByText("version 0");

      const stage = screen.getByRole("button", { name: /^Stage hunk/ });
      expect(stage).toBeDisabled();
      expect(stage).toHaveAttribute("title", "Show whitespace changes to stage hunks or lines");
      expect(view.component.hunkKey("stage")).toBe(false);
      await fireEvent.click(screen.getByText("version 0"));
      expect(screen.queryByRole("button", { name: /Stage 1 line/ })).not.toBeInTheDocument();
      expect(onhunk).not.toHaveBeenCalled();
    } finally {
      prefs.ignoreWhitespace = false;
    }
  });

  it("has no hunk buttons where only whole files stage", async () => {
    setup({ perHunk: false });
    await screen.findByText("version 0");

    expect(screen.queryByRole("button", { name: /hunk/ })).not.toBeInTheDocument();
  });

  it("the layout button switches to side by side and back", async () => {
    setup();
    await screen.findByText("version 0");
    expect(document.querySelector("tr.pair")).toBeNull();

    const layout = screen.getByRole("button", { name: "Side by side" });
    expect(layout).toHaveAttribute("aria-pressed", "false");
    await fireEvent.click(layout);
    expect(document.querySelector("tr.pair")).not.toBeNull();
    expect(localStorage.getItem("gitgud.diff.split")).toBe("1");
    expect(layout).toHaveAttribute("aria-pressed", "true");

    await fireEvent.click(layout);
    expect(document.querySelector("tr.pair")).toBeNull();
  });

  it("names the file, then its folder, and keeps the rest in the menu", async () => {
    prefs.ignoreWhitespace = false;
    mockCommands({ file_stamp: () => "same", file_diff: () => diff("a line") });
    const onhistory = vi.fn();
    const onblame = vi.fn();
    render(WorkingFileDiff, { repoId: 3, path: "Assets/Boat/Engine.cs", side: "staged", revision: 0, perHunk: true, onhunk: vi.fn(), onhistory, onblame });
    await screen.findByText("a line");

    expect(screen.getByText("Engine.cs").parentElement).toHaveTextContent("Engine.csAssets/Boat");
    expect(screen.getByText("staged")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "File history" }));
    expect(onhistory).toHaveBeenCalledWith("Assets/Boat/Engine.cs");

    const more = screen.getByRole("button", { name: "More for this file" });
    await fireEvent.click(more);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Blame" }));
    expect(onblame).toHaveBeenCalledWith("Assets/Boat/Engine.cs");

    await fireEvent.click(more);
    const ws = screen.getByRole("menuitemcheckbox", { name: "Ignore whitespace" });
    expect(ws).toHaveAttribute("aria-checked", "false");
    await fireEvent.click(ws);
    expect(prefs.ignoreWhitespace).toBe(true);
    prefs.ignoreWhitespace = false;
  });

  it("draws no layout or whitespace control where no text diff shows", async () => {
    mockCommands({ file_stamp: () => "same", file_diff: () => ({ path: "Art/t.png", binary: true, hunks: [] }) });
    render(WorkingFileDiff, { repoId: 3, path: "Art/t.png", side: "staged", revision: 4, perHunk: false, onhunk: () => {} });
    await screen.findByAltText("HEAD");
    expect(screen.queryByRole("button", { name: "Side by side" })).toBeNull();
    expect(screen.queryByRole("button", { name: "More for this file" })).toBeNull();
  });

  it("reloads when the status revision moves", async () => {
    const { view } = setup();
    await screen.findByText("version 0");

    await view.rerender({ repoId: 3, path: "f.txt", side: "unstaged", revision: 1, perHunk: true, onhunk: () => {} });

    expect(await screen.findByText("version 1")).toBeInTheDocument();
  });

  it("shows why a diff can't be read", async () => {
    mockCommands({
      file_stamp: () => "same",
      file_diff: () => {
        throw "f.txt is conflicted: resolve it, then stage the whole file";
      },
    });
    render(WorkingFileDiff, { repoId: 3, path: "f.txt", side: "unstaged", revision: 0, perHunk: true, onhunk: () => {} });

    expect(await screen.findByRole("alert")).toHaveTextContent("conflicted");
  });

  it("shows a binary image as an image diff of the side's two versions", async () => {
    mockCommands({ file_stamp: () => "same", file_diff: () => ({ path: "Art/t.png", binary: true, hunks: [] }) });
    const view = render(WorkingFileDiff, { repoId: 3, path: "Art/t.png", side: "staged", revision: 4, perHunk: false, onhunk: () => {} });

    expect(await screen.findByAltText("HEAD")).toHaveAttribute("src", expect.stringContaining("path=Art%2Ft.png&at=head&v=4"));
    expect(screen.getByAltText("Staged")).toHaveAttribute("src", expect.stringContaining("at=index"));

    await view.rerender({ repoId: 3, path: "Art/t.png", side: "unstaged", revision: 4, perHunk: false, onhunk: () => {} });
    expect(await screen.findByAltText("On disk")).toHaveAttribute("src", expect.stringContaining("at=worktree"));
    expect(screen.getByAltText("Index")).toHaveAttribute("src", expect.stringContaining("at=index"));
  });

  it("a status read loads an image again only when the file itself moved", async () => {
    let stamp = "one";
    const calls = mockCommands({
      file_diff: () => ({ path: "Art/t.png", binary: true, hunks: [] }),
      file_stamp: () => stamp,
    });
    const props = { repoId: 3, path: "Art/t.png", side: "staged" as const, revision: 4, perHunk: false, onhunk: () => {} };
    const view = render(WorkingFileDiff, props);
    expect(await screen.findByAltText("HEAD")).toHaveAttribute("src", expect.stringContaining("&v=4"));
    const stamps = () => calls.filter((c) => c.cmd === "file_stamp").length;
    await vi.waitFor(() => expect(stamps()).toBe(1));

    await view.rerender({ ...props, revision: 5 });
    await vi.waitFor(() => expect(stamps()).toBe(2));
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.getByAltText("HEAD")).toHaveAttribute("src", expect.stringContaining("&v=4"));

    stamp = "two";
    await view.rerender({ ...props, revision: 6 });
    await vi.waitFor(() => expect(screen.getByAltText("HEAD")).toHaveAttribute("src", expect.stringContaining("&v=6")));
  });

  it("a status read loads the text diff again only when the file itself moved", async () => {
    let stamp = "one";
    const calls = mockCommands({ file_diff: () => diff("text"), file_stamp: () => stamp });
    const view = mountLive(WorkingFileDiff, { repoId: 3, path: "f.txt", side: "unstaged", revision: 4, perHunk: true, onhunk: () => {} });
    await screen.findByText("text");
    const count = (cmd: string) => calls.filter((c) => c.cmd === cmd).length;
    await vi.waitFor(() => expect(count("file_stamp")).toBe(1));

    view.props.revision = 5;
    await vi.waitFor(() => expect(count("file_stamp")).toBe(2));
    await new Promise((r) => setTimeout(r, 0));
    expect(count("file_diff")).toBe(1);

    stamp = "two";
    view.props.revision = 6;
    await vi.waitFor(() => expect(count("file_diff")).toBe(2));
    view.destroy();
  });

  it("fetches an unhydrated non-image LFS binary object and refreshes its diff metadata", async () => {
    const oid = "ab".repeat(32);
    let hydrated = false;
    const calls = mockCommands({
      file_stamp: () => "same",
      file_diff: () => ({
        path: "Assets/Data.bin",
        binary: true,
        hunks: [],
        binaryMeta: {
          before: { size: 1024, lfs: true, oid: "00".repeat(32), hydrated: true },
          after: { size: 4096, lfs: true, oid, hydrated },
        },
      }),
      lfs_fetch_object: () => {
        hydrated = true;
        return true;
      },
    });
    render(WorkingFileDiff, {
      repoId: 3,
      path: "Assets/Data.bin",
      side: "staged",
      revision: 0,
      perHunk: false,
      onhunk: () => {},
    });

    const btn = await screen.findByRole("button", { name: "Fetch LFS object (4.0 KB)" });
    await fireEvent.click(btn);

    expect(calls.find((c) => c.cmd === "lfs_fetch_object")?.args).toEqual({
      id: 3,
      oid,
      size: 4096,
      path: "Assets/Data.bin",
    });
    await waitFor(() => expect(screen.getAllByText("Downloaded")).toHaveLength(2));
  });

  it("opens a prefab in Visual first, and the view is remembered per format", async () => {
    prefs.views = {};
    const structural = { path: "Gun.prefab", addedObjects: 1, removedObjects: 0, modifiedProperties: 0, objects: [] };
    const calls = mockCommands({
      file_stamp: () => "same",
      file_diff: () => diff("raw yaml line"),
      unity_diff: () => structural,
      unity_asset_info: () => ({ binary: false, classId: 1, size: 120, objects: 1 }),
      model_info: () => {
        throw "Gun.prefab is not in that version";
      },
    });
    render(WorkingFileDiff, { repoId: 3, path: "Gun.prefab", side: "unstaged", perHunk: false, revision: 0, onhunk: vi.fn() });
    expect(await screen.findByRole("application", { name: "3D preview of Gun.prefab" })).toBeInTheDocument();
    // Its lazy modules have loaded once it asks for the model: none are left loading after the test.
    await waitFor(() => expect(calls.some((c) => c.cmd === "model_info")).toBe(true), { timeout: 5000 });
    expect(screen.getByRole("radio", { name: "3D" })).toHaveAttribute("aria-checked", "true");
    await fireEvent.click(screen.getByRole("radio", { name: "Structure" }));
    expect(JSON.parse(localStorage.getItem("gitgud.views") ?? "{}")).toEqual({ prefab: "structure" });
    expect(screen.queryByRole("application")).toBeNull();
    expect(await screen.findByText("+1 object")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("radio", { name: "Text" }));
    expect(await screen.findByText("raw yaml line")).toBeInTheDocument();
  });

  it("puts a viewer's facts beside the name and its expand in the file's bar", async () => {
    mockCommands({
      file_stamp: () => "1",
      data_tables: () => ({ kind: "CSV", compared: true, tables: [tableDiff(["id"], [row("added", "foil")])] }),
    });
    const { rerender } = render(WorkingFileDiff, { repoId: 3, path: "Boats.csv", side: "unstaged", perHunk: false, revision: 0, onhunk: vi.fn() });

    expect((await screen.findByText("CSV · 1 row")).closest(".fbar")).not.toBeNull();
    const expand = screen.getByRole("button", { name: "Fill the window" });
    await fireEvent.click(expand);
    const viewer = document.querySelector<HTMLElement>(".viewer")!;
    expect(viewer).toHaveClass("expanded");
    expect(viewer).toHaveFocus();
    await fireEvent.keyDown(viewer, { key: "Escape" });
    expect(viewer).not.toHaveClass("expanded");

    // Over the lists first, where there are lists.
    const onexpand = vi.fn();
    await rerender({ onexpand });
    expect(screen.queryByRole("button", { name: "Fill the window" })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Expand the diff" }));
    expect(onexpand).toHaveBeenCalled();
  });

  it("shows a loading bar instead of the old view while a slow structural diff loads", async () => {
    prefs.views = { prefab: "structure" };
    let finish: (() => void) | null = null;
    const structural = { path: "Gun.prefab", addedObjects: 1, removedObjects: 0, modifiedProperties: 0, objects: [] };
    mockCommands({
      file_stamp: () => "same",
      file_diff: () => diff("raw yaml line"),
      unity_diff: () => (finish ? new Promise((resolve) => (finish = () => resolve(structural))) : structural),
    });
    render(WorkingFileDiff, { repoId: 3, path: "Gun.prefab", side: "unstaged", revision: 0, perHunk: true, onhunk: vi.fn() });
    expect(await screen.findByText("+1 object")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("radio", { name: "Text" }));
    expect(await screen.findByText("raw yaml line")).toBeInTheDocument();

    finish = () => {};
    await fireEvent.click(screen.getByRole("radio", { name: "Structure" }));

    expect(await screen.findByRole("progressbar", { name: "Loading structural diff…" })).toBeInTheDocument();
    expect(screen.queryByText("raw yaml line")).toBeNull();
    finish();
    expect(await screen.findByText("+1 object")).toBeInTheDocument();
    expect(screen.queryByRole("progressbar")).toBeNull();
  });
});
