import { emit } from "@tauri-apps/api/event";
import { describe, expect, it, vi } from "vitest";
import type { LibraryRepo, LibrarySnapshot, RepoSummary } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import { Library } from "./library.svelte";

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

const repo = (name: string, cached: RepoSummary | null = null): LibraryRepo => ({
  id: `r-${name}`,
  name,
  path: `C:/work/${name}`,
  folderId: null,
  pinned: false,
  order: 0,
  lastOpened: null,
  cached,
});

const snap = (...repos: LibraryRepo[]): LibrarySnapshot => ({
  version: 1,
  folders: [],
  repos,
  tabs: { openPaths: [], activePath: null },
  undoAction: null,
  redoAction: null,
});

const REQUEST = { url: "https://example.invalid/kart.git", dest: "C:/work/kart", folderPath: null, longPaths: false, lfsPartial: false };

/** A Library already read, holding `repos`. */
function library(...repos: LibraryRepo[]) {
  const lib = new Library();
  lib.snapshot = snap(...repos);
  lib.ready = true;
  return lib;
}

describe("Library", () => {
  it("restores the last run's tabs, unless gitgud was started on a repo", async () => {
    const saved = { ...snap(repo("boat"), repo("kart")), tabs: { openPaths: ["C:/work/boat", "C:/work/kart"], activePath: "C:/work/kart" } };
    mockCommands({ launch_path: () => null, library_load: () => saved });
    const lib = new Library();
    await lib.load();
    expect(lib.ready).toBe(true);
    expect(lib.tabs.activePath).toBe("C:/work/kart");

    mockCommands({ launch_path: () => "C:/other", library_load: () => saved, library_save_tabs: () => null });
    const launched = new Library();
    await launched.load();
    expect(launched.tabs.list.map((t) => t.path)).toEqual(["C:/other"]);
  });

  it("tells a Library it can't read, and saves nothing over it", async () => {
    const calls = mockCommands({
      launch_path: () => "C:/work/boat",
      library_load: () => {
        throw new Error("library.json: bad JSON");
      },
    });
    const lib = new Library();
    await lib.load();
    expect(lib.unreadable?.message).toContain("bad JSON");
    expect(lib.tabs.activePath).toBe("C:/work/boat");
    expect(calls.some((c) => c.cmd === "library_save_tabs")).toBe(false);
  });

  it("reads each repo's first status once, and again only after a failure or once it is listed anew", async () => {
    const asked: string[][] = [];
    let fails = true;
    mockCommands({
      library_summaries: ({ paths }) => {
        asked.push(paths);
        if (fails) {
          throw new Error("disk busy");
        }
        return [];
      },
    });
    const lib = library(repo("boat"), repo("kart", summary("C:/work/kart")));
    const { repos } = lib.snapshot;
    await lib.readMissing(repos);
    expect(lib.error?.message).toBe("disk busy");
    fails = false;
    await Promise.all([lib.readMissing(repos), lib.readMissing(repos)]);
    await lib.readMissing(repos);
    expect(asked).toEqual([["C:/work/boat"], ["C:/work/boat"]]);

    lib.snapshot = snap();
    await lib.readMissing([]);
    lib.snapshot = snap(...repos);
    await lib.readMissing(repos);
    expect(asked).toHaveLength(3);
  });

  it("shows fetched statuses in the list and the open tab, and tells the first failures", async () => {
    const lib = library(repo("boat"), repo("kart"));
    mockCommands({
      library_save_tabs: () => null,
      fetch_many: async ({ paths }) => {
        for (const [i, path] of ["a", "b", "c", "d"].entries()) {
          await emit("fetch-many-progress", { done: i, total: 4, path: `C:/work/${path}`, error: "no network" });
        }
        return [summary(paths[0], { dirtyCount: 2 })];
      },
    });
    const stop = await lib.follow();
    lib.open("C:/work/boat");
    await lib.fetch(["C:/work/boat"]);
    stop();
    expect(lib.fetching).toBe(false);
    expect(lib.snapshot.repos.map((r) => r.cached?.dirtyCount)).toEqual([2, undefined]);
    expect(lib.tabs.list[0].dirtyCount).toBe(2);
    expect(lib.error?.message).toBe("Fetch failed for a: no network; b: no network; c: no network (+1 more)");
  });

  it("says nothing of a cancelled fetch", async () => {
    mockCommands({ fetch_many: () => Promise.reject({ kind: "cancelled", message: "cancelled" }) });
    const lib = library(repo("boat"));
    await lib.fetch(["C:/work/boat"]);
    expect(lib.error).toBeNull();
  });

  it("opens a finished clone, and still tells a Library that can't be read again", async () => {
    mockCommands({
      clone_repo: () => "C:/work/kart",
      library_save_tabs: () => null,
      library_load: () => {
        throw new Error("library.json: locked");
      },
    });
    const beforeOpen = vi.fn();
    const lib = new Library(beforeOpen);
    lib.ready = true;
    await lib.clone(REQUEST);
    expect(lib.cloning).toBeNull();
    expect(lib.tabs.activePath).toBe("C:/work/kart");
    expect(beforeOpen).toHaveBeenCalledOnce();
    expect(lib.error?.message).toBe("library.json: locked");
  });

  it("tells a failed clone in its dialog, or over the tabs once that is closed", async () => {
    const clone = Promise.withResolvers<string>();
    mockCommands({ clone_repo: () => Promise.reject(new Error("no such host")) });
    const lib = library();
    await lib.clone(REQUEST);
    expect(lib.cloning?.error).toContain("no such host");
    expect(lib.error).toBeNull();

    mockCommands({ clone_repo: () => clone.promise });
    const running = lib.clone(REQUEST);
    lib.closeClone();
    clone.reject(new Error("no such host"));
    await running;
    expect(lib.cloning).toBeNull();
    expect(lib.error?.message).toContain("no such host");
  });
});
