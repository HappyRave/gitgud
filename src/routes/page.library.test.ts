import { emit } from "@tauri-apps/api/event";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { RepoSummary } from "$lib/api";
import { Failure } from "$lib/failure";
import { mkOpened } from "$lib/test/fixtures";
import { app, EMPTY_LIB, type Handlers, resetPageTestState, ROW } from "$lib/test/page";
import Page from "./+page.svelte";

afterEach(resetPageTestState);

const summary = (path: string, over: Partial<RepoSummary> = {}): RepoSummary => ({
  path,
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
  lastActivity: null,
  host: "other",
  isUnity: false,
  checkedAt: 0,
  ...over,
});

/** A repository of the Library at `C:/work/<name>`. */
const entry = (name: string, over: Partial<RepoSummary> = {}) => ({
  id: `r-${name}`,
  name,
  path: `C:/work/${name}`,
  folderId: null,
  pinned: false,
  order: 0,
  lastOpened: null,
  cached: summary(`C:/work/${name}`, over),
});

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

describe("start page: tabs", () => {
  /** alpha (repo 1) and beta (repo 2) were open when gitgud closed, beta in front. */
  const twoTabs = (extra: Handlers = {}) =>
    app({
      library_load: () => ({
        ...EMPTY_LIB,
        repos: [entry("alpha", { dirtyCount: 4 }), entry("beta")],
        tabs: { openPaths: ["C:/work/alpha", "C:/work/beta"], activePath: "C:/work/beta" },
      }),
      open_repo: ({ path }) => mkOpened({ id: path.endsWith("alpha") ? 1 : 2, root: path }),
      graph_rows: ({ id }) => [{ ...ROW, subject: id === 1 ? "alpha commit" : "beta commit" }],
      ...extra,
    });

  it("restores saved session tabs on launch when GITGUD_OPEN is empty", async () => {
    const calls = twoTabs();
    render(Page);

    expect(await screen.findByText("beta commit")).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "Library" })).toHaveAttribute("aria-selected", "false");
    expect(screen.getByRole("tab", { name: /beta/ })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByLabelText("4 uncommitted")).toBeInTheDocument();
    // The shown tab opens first, the others behind it once it's read.
    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "open_repo" || c.cmd === "repo_state").map((c) => [c.cmd, c.args])).toEqual([
        ["open_repo", { path: "C:/work/beta" }],
        ["repo_state", { id: 2 }],
        ["open_repo", { path: "C:/work/alpha" }],
        ["repo_state", { id: 1 }],
      ]),
    );
    const shown = () => calls.filter((c) => c.cmd === "set_repo_shown" && (c.args as { shown: boolean }).shown).map((c) => (c.args as { id: number }).id);
    expect(shown()).toEqual([2]);

    await fireEvent.click(screen.getByRole("tab", { name: /alpha/ }));
    expect(await screen.findByText("alpha commit")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("tab", { name: /beta/ }));
    expect(shown()).toEqual([2, 1, 2]);
    expect(calls.filter((c) => c.cmd === "open_repo")).toHaveLength(2);
  });

  it("a restored tab that can't open behind the shown one stays, and says why once shown", async () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    twoTabs({
      open_repo: ({ path }) => {
        if (path.endsWith("alpha")) {
          throw "C:/work/alpha is not inside a git repository";
        }
        return mkOpened({ id: 2, root: path });
      },
    });
    render(Page);
    await screen.findByText("beta commit");
    await vi.waitFor(() => expect(logged).toHaveBeenCalledOnce());
    logged.mockRestore();
    expect(screen.queryByRole("alert")).toBeNull();

    await fireEvent.click(screen.getByRole("tab", { name: /alpha/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("C:/work/alpha is not inside a git repository");
    expect(screen.queryByRole("tab", { name: /alpha/ })).toBeNull();
  });

  it("closing a tab not opened yet skips open_repo and close_repo", async () => {
    // beta never finishes opening, so alpha still waits.
    const calls = twoTabs({ open_repo: () => new Promise(() => {}) });
    render(Page);
    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "open_repo")).toBe(true));

    await fireEvent.click(screen.getByRole("button", { name: "Close alpha" }));
    expect(screen.queryByRole("tab", { name: /alpha/ })).toBeNull();
    expect(calls.filter((c) => c.cmd === "open_repo")).toHaveLength(1);
    expect(calls.filter((c) => c.cmd === "close_repo")).toHaveLength(0);
  });

  it("a hidden tab keeps its count current but reads only once shown", async () => {
    const calls = twoTabs({
      refresh_repo: ({ id }) => mkOpened({ id, root: id === 1 ? "C:/work/alpha" : "C:/work/beta" }),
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

  it("Ctrl+P opens a repo by name, Ctrl+Tab cycles the tabs, and Ctrl+W closes any but the Library", async () => {
    const calls = app({ library_load: () => ({ ...EMPTY_LIB, repos: [entry("alpha")] }) });
    render(Page);
    await screen.findByText("alpha");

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

describe("the repositories in the Library", () => {
  const LIB = { ...EMPTY_LIB, repos: [entry("alpha"), entry("beta")] };

  it("Scan a folder adds the repositories found in it", async () => {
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
      library_mutate: () => ({ ...LIB, repos: [...LIB.repos, entry("gamma")], undoAction: "Add repository" }),
    });
    render(Page);
    await screen.findByText("alpha");

    await fireEvent.click(screen.getByRole("button", { name: "Scan a folder…" }));
    const scanDlg = await screen.findByRole("dialog", { name: /Add repositories · scan/ });
    await fireEvent.click(within(scanDlg).getByRole("button", { name: "Add 1 repo" }));
    expect(await screen.findByText("gamma")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "library_mutate")?.args).toMatchObject({
      op: { kind: "addRepos", entries: [{ path: "C:/work/scan-root/games/gamma" }] },
    });
  });

  it("Fetch visible fetches them, shows what came in, and names the one that failed", async () => {
    let done = (_: RepoSummary[]) => {};
    const calls = app({
      library_load: () => LIB,
      library_summaries: ({ paths }) => paths.map((p) => summary(p)),
      fetch_many: () => new Promise<RepoSummary[]>((resolve) => (done = resolve)),
    });
    render(Page);
    await screen.findByText("alpha");

    await fireEvent.click(screen.getByRole("button", { name: "Fetch visible" }));
    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "fetch_many").map((c) => c.args)).toEqual([{ paths: ["C:/work/alpha", "C:/work/beta"] }]),
    );
    await emit("fetch-many-progress", { done: 2, total: 2, path: "C:/work/beta", error: "no route to host" });
    done([summary("C:/work/alpha", { behind: 7 }), summary("C:/work/beta")]);

    expect(await screen.findByRole("alert")).toHaveTextContent("Fetch failed for beta: no route to host");
    expect(screen.getByText("alpha").closest("[draggable]")).toHaveTextContent("7");
  });

  it("Locate points a moved repository at its new folder", async () => {
    const calls = app({
      library_load: () => ({ ...EMPTY_LIB, repos: [entry("gone", { missing: true })] }),
      library_summaries: ({ paths }) => paths.map((p) => summary(p, { missing: true })),
      library_mutate: () => ({ ...EMPTY_LIB, repos: [entry("found")] }),
      "plugin:dialog|open": () => "D:/moved/found",
    });
    render(Page);

    await fireEvent.click(await screen.findByRole("button", { name: "Locate…" }));
    expect(await screen.findByText("found")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "library_mutate")?.args).toEqual({
      op: { kind: "locateRepo", id: "r-gone", newPath: "D:/moved/found" },
    });
    expect(screen.queryByRole("button", { name: "Locate…" })).toBeNull();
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
