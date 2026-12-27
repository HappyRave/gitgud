import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { LibrarySnapshot } from "$lib/api";
import { Library } from "$lib/library/library.svelte";
import { mockCommands } from "$lib/test/ipc";
import { vitalsSample } from "$lib/test/vitals";
import LibraryView from "./LibraryView.svelte";

const GIT = Promise.resolve({ path: "C:/git/git.exe", version: "2.56.1", source: "system" as const });

const SNAP: LibrarySnapshot = {
  version: 1,
  folders: [
    { id: "f-studio", name: "Studio", parentId: null, order: 0 },
    { id: "f-vr", name: "VR", parentId: "f-studio", order: 0 },
  ],
  repos: [
    {
      id: "r-vr",
      name: "quest-racer",
      path: "D:/Work/quest-racer",
      folderId: "f-vr",
      pinned: true,
      order: 0,
      lastOpened: 1000,
      cached: {
        path: "D:/Work/quest-racer",
        missing: false,
        branch: "develop",
        detached: false,
        dirtyCount: 4,
        untrackedCount: 1,
        ahead: 1,
        behind: 2,
        fetchedAt: 900,
        locksHeld: 2,
        locksCheckedAt: 900,
        lastActivity: 1000,
        host: "gitHub",
        isUnity: true,
        checkedAt: 1000,
      },
    },
    {
      id: "r-miss",
      name: "old-jam",
      path: "D:/Gone/old-jam",
      folderId: null,
      pinned: false,
      order: 1,
      lastOpened: 500,
      cached: {
        path: "D:/Gone/old-jam",
        missing: true,
        branch: null,
        detached: false,
        dirtyCount: 0,
        untrackedCount: 0,
        ahead: 0,
        behind: 0,
        fetchedAt: null,
        locksHeld: 0,
        locksCheckedAt: null,
        lastActivity: 500,
        host: "bitbucket",
        isUnity: false,
        checkedAt: 1000,
      },
    },
  ],
  tabs: { openPaths: [], activePath: null },
  undoAction: "Move folder",
  redoAction: null,
};

function setup(snap = SNAP) {
  const calls = mockCommands({
    vitals: () => ({ samples: [vitalsSample({ cpu: 3, appBytes: 120e6, viewBytes: 290e6 })], traffic: [] }),
    repo_caches: ({ roots }) => roots.map((root) => ({ root, previewBytes: 0, previewModels: 0, previewTextures: 0, previewGeometry: 0, unityBytes: 0, metaFiles: 0 })),
    library_mutate: ({ op }) => {
      if (op.kind === "createFolder") {
        return {
          ...snap,
          folders: [...snap.folders, { id: "f-new", name: op.name, parentId: op.parentId ?? null, order: 1 }],
        };
      }
      if (op.kind === "pinRepo") {
        return {
          ...snap,
          repos: snap.repos.map((r) => (r.id === op.id ? { ...r, pinned: op.pinned } : r)),
        };
      }
      if (op.kind === "removeRepo") {
        return {
          ...snap,
          repos: snap.repos.filter((r) => r.id !== op.id),
        };
      }
      return snap;
    },
  });
  const library = new Library();
  library.snapshot = snap;
  library.ready = true;
  const open = vi.spyOn(library, "open").mockReturnValue();
  const locate = vi.spyOn(library, "locate").mockResolvedValue();
  const fetch = vi.spyOn(library, "fetch").mockResolvedValue();
  const rescan = vi.spyOn(library, "rescan").mockResolvedValue();
  render(LibraryView, { library, git: GIT });
  return { calls, library, open, locate, fetch, rescan };
}

describe("LibraryView", () => {
  it("draws a hollow dot when a repo only has untracked files", () => {
    const repo = SNAP.repos[0];
    setup({
      ...SNAP,
      repos: [{ ...repo, cached: { ...repo.cached!, dirtyCount: 2, untrackedCount: 2 } }],
    });
    const [dot, cell] = screen.getAllByTitle("2 untracked");
    expect(dot).toHaveClass("dot", "hollow");
    expect(cell).toHaveTextContent("2 untracked");
  });

  it("offers Rescan on a folder's right-click menu", async () => {
    const { rescan } = setup();
    const studio = screen.getAllByRole("button").find((b) => b.classList.contains("it") && b.textContent?.includes("Studio"))!;
    await fireEvent.contextMenu(studio);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Rescan…" }));
    expect(rescan).toHaveBeenCalledWith("f-studio");
  });

  it("offers the folder menu on a folder's header in the list too", async () => {
    const { rescan } = setup();
    await fireEvent.contextMenu(screen.getByText("Studio / VR", { selector: ".gh b" }));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Rescan…" }));
    expect(rescan).toHaveBeenCalledWith("f-vr");
  });

  it("moves a dragged repo or folder where it's dropped, but never a folder into itself", async () => {
    const { calls } = setup();
    const sidebar = (name: string) => screen.getAllByRole("button").find((b) => b.classList.contains("it") && b.textContent?.includes(name))!;
    const moves = () => calls.filter((c) => c.cmd === "library_mutate").map((c) => (c.args as { op: unknown }).op);
    const drag = async (from: Element, to: Element) => {
      await fireEvent.dragStart(from);
      await fireEvent.dragOver(to);
      await fireEvent.drop(to);
      await fireEvent.dragEnd(from);
    };

    const repoRow = screen.getByText("old-jam").closest("[draggable]")!;
    await drag(repoRow, sidebar("Studio"));
    await vi.waitFor(() => expect(moves()).toEqual([{ kind: "moveRepo", id: "r-miss", folderId: "f-studio", order: 0 }]));

    await drag(sidebar("VR"), sidebar("VR"));
    await drag(sidebar("VR"), sidebar("Studio"));
    await vi.waitFor(() => expect(moves().slice(1)).toEqual([{ kind: "moveFolder", id: "f-vr", parentId: "f-studio", order: 0 }]));
  });

  it("renames and deletes a folder, and removes a repo, from their menus", async () => {
    const { calls } = setup();
    const ops = () => calls.filter((c) => c.cmd === "library_mutate").map((c) => (c.args as { op: unknown }).op);
    const choose = async (on: Element, item: string | RegExp) => {
      await fireEvent.contextMenu(on);
      await fireEvent.click(screen.getByRole("menuitem", { name: item }));
    };
    const vr = () => screen.getByText("Studio / VR", { selector: ".gh b" });

    await choose(vr(), /^Rename/);
    const box = screen.getByRole("textbox", { name: "Rename folder" });
    expect(box).toHaveValue("VR");
    await fireEvent.input(box, { target: { value: "Quest" } });
    await fireEvent.keyDown(box, { key: "Enter" });
    await vi.waitFor(() => expect(ops().at(-1)).toEqual({ kind: "renameFolder", id: "f-vr", name: "Quest" }));

    await choose(vr(), /^Delete/);
    await vi.waitFor(() => expect(ops().at(-1)).toEqual({ kind: "deleteFolder", id: "f-vr" }));

    await choose(screen.getByText("old-jam"), /^Remove from gitgud/);
    await vi.waitFor(() => expect(ops().at(-1)).toEqual({ kind: "removeRepo", id: "r-miss" }));
    expect(ops()).toHaveLength(3);
  });

  it("forgets a cancelled drag, so a later drop moves nothing", async () => {
    const { calls } = setup();
    const repoRow = screen.getByText("old-jam").closest("[draggable]")!;
    const studio = screen.getAllByRole("button").find((b) => b.classList.contains("it") && b.textContent?.includes("Studio"))!;
    await fireEvent.dragStart(repoRow);
    await fireEvent.dragEnd(repoRow);
    await fireEvent.dragOver(studio);
    expect(studio).not.toHaveClass("drop");
    await fireEvent.drop(studio);
    expect(calls.some((c) => c.cmd === "library_mutate" && (c.args as { op: { kind: string } }).op.kind === "moveRepo")).toBe(false);
  });

  it("marks Unity projects with the Unity logo", () => {
    setup();
    expect(screen.getByRole("img", { name: "Unity project" }).tagName).toBe("svg");
  });

  it("draws a solid dot when tracked files changed", () => {
    setup();
    const [dot, cell] = screen.getAllByTitle("3 modified · 1 untracked");
    expect(dot).not.toHaveClass("hollow");
    expect(cell).toHaveTextContent("4 changed");
  });

  it("filters by smart filter, creates folders, handles missing Locate, fetch visible, and Ctrl+Z undo", async () => {
    const { calls, library, open, locate, fetch } = setup();

    expect(screen.getByText("quest-racer")).toBeInTheDocument();
    expect(screen.getByText("old-jam")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: /Missing on disk/ }));
    expect(screen.queryByText("quest-racer")).not.toBeInTheDocument();
    expect(screen.getByText("old-jam")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Locate…" }));
    expect(locate).toHaveBeenCalledWith("r-miss");

    await fireEvent.click(screen.getByRole("button", { name: /All repositories/ }));
    await fireEvent.click(screen.getByRole("button", { name: "Fetch visible" }));
    expect(fetch).toHaveBeenCalledWith(["D:/Work/quest-racer"]);

    await fireEvent.input(screen.getByRole("textbox", { name: "Filter repositories" }), { target: { value: "quest" } });
    await fireEvent.keyDown(screen.getByRole("textbox", { name: "Filter repositories" }), { key: "Enter" });
    expect(open).toHaveBeenCalledWith("D:/Work/quest-racer");

    await fireEvent.click(screen.getByRole("button", { name: "+ new" }));
    const folderBox = screen.getByRole("textbox", { name: "New folder name" });
    await fireEvent.input(folderBox, { target: { value: "Jams" } });
    await fireEvent.keyDown(folderBox, { key: "Enter" });
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "library_mutate" && (c.args as { op: { kind: string } }).op.kind === "createFolder")?.args).toEqual({
        op: { kind: "createFolder", name: "Jams", parentId: null },
      }),
    );
    await vi.waitFor(() => expect(library.snapshot.folders.map((f) => f.name)).toContain("Jams"));

    await fireEvent.click(within(screen.getByRole("region", { name: "Repositories" })).getByRole("button", { name: "Unpin quest-racer" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "library_mutate" && (c.args as { op: { kind: string } }).op.kind === "pinRepo")?.args).toEqual({
        op: { kind: "pinRepo", id: "r-vr", pinned: false },
      }),
    );

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    await vi.waitFor(() =>
      expect(calls.some((c) => c.cmd === "library_mutate" && (c.args as { op: { kind: string } }).op.kind === "undo")).toBe(true),
    );
  });
});
