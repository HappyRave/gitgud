import { emit } from "@tauri-apps/api/event";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Commands } from "$lib/api";
import { Failure } from "$lib/failure";
import { mkOpened } from "$lib/test/fixtures";
import { app, resetPageTestState, ROW } from "$lib/test/page";
import Page from "./+page.svelte";

afterEach(resetPageTestState);

describe("library rescan", () => {
  it("rescans a folder from its menu and applies adds and removals in one call", async () => {
    const LIB = {
      version: 1,
      folders: [{ id: "f-games", name: "Games", parentId: null, order: 0 }],
      repos: [
        { id: "r-gone", name: "doomed", path: "C:/Games/doomed", folderId: "f-games", pinned: false, order: 0, lastOpened: null, cached: null },
      ],
      tabs: { openPaths: [], activePath: null },
      undoAction: null,
      redoAction: null,
    };
    const calls = app({
      library_load: () => LIB,
      library_scan: () => ({
        root: "C:/Games",
        totalFound: 1,
        elapsedMs: 3,
        groups: [{ dir: "C:/Games", suggestedFolder: "Games", repos: [{ name: "fresh", path: "C:/Games/fresh", alreadyInLibrary: false }] }],
        gone: [{ id: "r-gone", name: "doomed", path: "C:/Games/doomed" }],
      }),
      library_mutate: () => ({ ...LIB, repos: [], undoAction: "Rescan: add 1, remove 1" }),
    });
    render(Page);

    const folder = await vi.waitFor(() => {
      const found = screen.getAllByRole("button").find((b) => b.classList.contains("it") && b.textContent?.includes("Games"));
      expect(found).toBeDefined();
      return found!;
    });
    await fireEvent.contextMenu(folder);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Rescan…" }));
    const dlg = await screen.findByRole("dialog", { name: "Rescan Games" });
    await fireEvent.click(within(dlg).getByRole("button", { name: "Add 1 · remove 1" }));

    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "library_mutate")?.args).toEqual({
        op: {
          kind: "applyScan",
          entries: [{ path: "C:/Games/fresh", folderPath: "Games", name: "fresh" }],
          removeIds: ["r-gone"],
        },
      }),
    );
    expect(calls.find((c) => c.cmd === "library_scan")?.args).toEqual({ target: { kind: "rescan", folderId: "f-games" } });
    expect(screen.queryByRole("dialog", { name: "Rescan Games" })).toBeNull();
  });
});

describe("start page: Milestone 2 Library & multi-tab workspace", () => {
  it("restores saved session tabs on launch when GITGUD_OPEN is empty", async () => {
    const LIB = {
      version: 1,
      folders: [{ id: "f-1", name: "Studio", parentId: null, order: 0 }],
      repos: [
        {
          id: "r-1",
          name: "alpha",
          path: "C:/work/alpha",
          folderId: "f-1",
          pinned: false,
          order: 0,
          lastOpened: 100,
          cached: {
            path: "C:/work/alpha",
            missing: false,
            branch: "main",
            detached: false,
            dirtyCount: 4,
            untrackedCount: 0,
            ahead: 0,
            behind: 0,
            fetchedAt: null,
            locksHeld: 0,
            locksCheckedAt: null,
            lastActivity: 100,
            host: "gitHub" as const,
            isUnity: false,
            checkedAt: 100,
          },
        },
        {
          id: "r-2",
          name: "beta",
          path: "C:/work/beta",
          folderId: "f-1",
          pinned: false,
          order: 1,
          lastOpened: 200,
          cached: null,
        },
      ],
      tabs: { openPaths: ["C:/work/alpha", "C:/work/beta"], activePath: "C:/work/beta" },
      undoAction: null,
      redoAction: null,
    };
    const calls = app({
      library_load: () => LIB,
      open_repo: ({ path }) => mkOpened({ id: path.endsWith("alpha") ? 1 : 2, root: path }),
      graph_rows: ({ id }) => [{ ...ROW, subject: id === 1 ? "alpha commit" : "beta commit" }],
    });
    render(Page);

    expect(await screen.findByText("beta commit")).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "Library" })).toHaveAttribute("aria-selected", "false");
    expect(screen.getByRole("tab", { name: /beta/ })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByLabelText("4 uncommitted")).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 50));
    // Only the active tab opens on launch; restored background tabs wait until shown.
    expect(calls.filter((c) => c.cmd === "open_repo" || c.cmd === "repo_state").map((c) => [c.cmd, c.args])).toEqual([
      ["open_repo", { path: "C:/work/beta" }],
      ["repo_state", { id: 2 }],
    ]);

    await fireEvent.click(screen.getByRole("tab", { name: /alpha/ }));
    expect(await screen.findByText("alpha commit")).toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "open_repo").map((c) => c.args)).toEqual([
      { path: "C:/work/beta" },
      { path: "C:/work/alpha" },
    ]);

    await fireEvent.click(screen.getByRole("tab", { name: /beta/ }));
    expect(calls.filter((c) => c.cmd === "open_repo")).toHaveLength(2);
  });

  it("closing an unopened background tab skips open_repo and close_repo", async () => {
    const repo = (id: string, name: string, order: number) => ({
      id,
      name,
      path: `C:/work/${name}`,
      folderId: null,
      pinned: false,
      order,
      lastOpened: 100,
      cached: null,
    });
    const calls = app({
      library_load: () => ({
        version: 1,
        folders: [],
        repos: [repo("r-1", "alpha", 0), repo("r-2", "beta", 1)],
        tabs: { openPaths: ["C:/work/alpha", "C:/work/beta"], activePath: "C:/work/beta" },
        undoAction: null,
        redoAction: null,
      }),
      open_repo: ({ path }) => mkOpened({ id: path.endsWith("alpha") ? 1 : 2, root: path }),
      graph_rows: ({ id }) => [{ ...ROW, subject: id === 1 ? "alpha commit" : "beta commit" }],
    });
    render(Page);
    await screen.findByText("beta commit");

    await fireEvent.click(screen.getByRole("button", { name: "Close alpha" }));
    expect(screen.queryByRole("tab", { name: /alpha/ })).toBeNull();
    expect(calls.filter((c) => c.cmd === "open_repo")).toHaveLength(1);
    expect(calls.filter((c) => c.cmd === "close_repo")).toHaveLength(0);
  });

  it("a hidden tab keeps its count current but reads only once shown", async () => {
    const repo = (id: string, name: string, order: number) => ({
      id,
      name,
      path: `C:/work/${name}`,
      folderId: null,
      pinned: false,
      order,
      lastOpened: 100,
      cached: null,
    });
    const calls = app({
      library_load: () => ({
        version: 1,
        folders: [],
        repos: [repo("r-1", "alpha", 0), repo("r-2", "beta", 1)],
        tabs: { openPaths: ["C:/work/alpha", "C:/work/beta"], activePath: "C:/work/beta" },
        undoAction: null,
        redoAction: null,
      }),
      open_repo: ({ path }) => mkOpened({ id: path.endsWith("alpha") ? 1 : 2, root: path }),
      refresh_repo: ({ id }) => mkOpened({ id, root: id === 1 ? "C:/work/alpha" : "C:/work/beta" }),
      graph_rows: ({ id }) => [{ ...ROW, subject: id === 1 ? "alpha commit" : "beta commit" }],
    });
    const statusExtrasFor = (id: number) => calls.filter((c) => c.cmd === "repo_status_extras" && (c.args as { id: number }).id === id).length;
    render(Page);
    await screen.findByText("beta commit");
    await vi.waitFor(() => expect(statusExtrasFor(2)).toBe(1));

    // Open alpha once, then hide it back under beta so it stays mounted in the background.
    await fireEvent.click(screen.getByRole("tab", { name: /alpha/ }));
    await screen.findByText("alpha commit");
    await vi.waitFor(() => expect(statusExtrasFor(1)).toBe(1));
    await fireEvent.click(screen.getByRole("tab", { name: /beta/ }));

    const refreshesOf1 = () => calls.filter((c) => c.cmd === "refresh_repo" && (c.args as { id: number }).id === 1).length;
    await emit("repo-changed", { id: 1, changes: 7 });
    expect(await screen.findByLabelText("7 uncommitted")).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 300));
    expect(refreshesOf1()).toBe(0);
    expect(statusExtrasFor(1)).toBe(1);

    await fireEvent.click(screen.getByRole("tab", { name: /alpha/ }));
    await vi.waitFor(() => expect(refreshesOf1()).toBe(1));
    await vi.waitFor(() => expect(statusExtrasFor(1)).toBe(2));
  });

  it("supports Ctrl+P quick switch, Ctrl+Tab cycling, Ctrl+W close without closing Library, and Scan a folder", async () => {
    const LIB = {
      version: 1,
      folders: [{ id: "f-1", name: "Work", parentId: null, order: 0 }],
      repos: [
        {
          id: "r-1",
          name: "alpha",
          path: "C:/work/alpha",
          folderId: "f-1",
          pinned: true,
          order: 0,
          lastOpened: 100,
          cached: {
            path: "C:/work/alpha",
            missing: false,
            branch: "main",
            detached: false,
            dirtyCount: 0,
            untrackedCount: 0,
            ahead: 0,
            behind: 0,
            fetchedAt: null,
            locksHeld: 0,
            locksCheckedAt: null,
            lastActivity: 100,
            host: "gitHub" as const,
            isUnity: false,
            checkedAt: 100,
          },
        },
      ],
      tabs: { openPaths: [], activePath: null },
      undoAction: null,
      redoAction: null,
    };
    const calls = app({
      library_load: () => LIB,
      "plugin:dialog|open": () => "C:/work/scan-root",
      library_scan: () => ({
        root: "C:/work/scan-root",
        totalFound: 1,
        elapsedMs: 15,
        groups: [
          {
            dir: "C:/work/scan-root/games",
            suggestedFolder: "Work / games",
            repos: [{ name: "gamma", path: "C:/work/scan-root/games/gamma", alreadyInLibrary: false }],
          },
        ],
        gone: [],
      }),
      library_mutate: ({ op }) => ({
        ...LIB,
        repos:
          op.kind === "addRepos"
            ? [
                ...LIB.repos,
                {
                  id: "r-2",
                  name: op.entries[0].name ?? "gamma",
                  path: op.entries[0].path,
                  folderId: "f-1",
                  pinned: false,
                  order: 1,
                  lastOpened: null,
                  cached: null,
                },
              ]
            : LIB.repos,
        undoAction: "Add repository",
      }),
    });
    render(Page);
    await screen.findByText("alpha");

    await fireEvent.click(screen.getByRole("button", { name: "Scan a folder…" }));
    const scanDlg = await screen.findByRole("dialog", { name: /Add repositories · scan/ });
    await fireEvent.click(within(scanDlg).getByRole("button", { name: "Add 1 repo" }));
    await vi.waitFor(() => {
      const add = calls.find((c): c is { cmd: "library_mutate"; args: Commands["library_mutate"]["args"] } => c.cmd === "library_mutate");
      expect(add?.args.op.kind === "addRepos" ? add.args.op.entries : []).toHaveLength(1);
    });

    await fireEvent.keyDown(window, { key: "p", ctrlKey: true });
    const qs = await screen.findByRole("dialog", { name: "Go to repository" });
    await fireEvent.input(within(qs).getByRole("textbox", { name: "Go to repository" }), { target: { value: "alp" } });
    await fireEvent.keyDown(qs, { key: "Enter" });

    expect(await screen.findByText("first commit")).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: /alpha/ })).toHaveAttribute("aria-selected", "true");

    await fireEvent.keyDown(window, { key: "Tab", ctrlKey: true, shiftKey: true });
    expect(screen.getByRole("tab", { name: "Library" })).toHaveAttribute("aria-selected", "true");

    await fireEvent.keyDown(window, { key: "w", ctrlKey: true });
    expect(calls.some((c) => c.cmd === "close_repo")).toBe(false);

    await fireEvent.keyDown(window, { key: "Tab", ctrlKey: true });
    expect(screen.getByRole("tab", { name: /alpha/ })).toHaveAttribute("aria-selected", "true");
    await fireEvent.keyDown(window, { key: "w", ctrlKey: true });
    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "close_repo")?.args).toEqual({ id: 1 }));
    expect(screen.getByRole("tab", { name: "Library" })).toHaveAttribute("aria-selected", "true");
  });
});

describe("a Library that can't be read", () => {
  it("says so instead of looking empty, offers its folder, and saves nothing over it", async () => {
    const calls = app({
      library_load: () => {
        throw new Failure("corrupt library file C:/data/library.json: expected value at line 1", "libraryDamaged");
      },
      library_reveal: () => null,
      "plugin:dialog|open": () => "C:/work/repo",
    });
    render(Page);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Your Library can't be read");
    await fireEvent.click(within(alert).getByRole("button", { name: "Open its folder" }));
    expect(calls.some((c) => c.cmd === "library_reveal")).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: "New tab" }));
    expect(await screen.findByText("first commit")).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "library_mutate" || c.cmd === "library_save_tabs")).toBe(false);
  });
});
