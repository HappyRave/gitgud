import { describe, expect, it, vi } from "vitest";
import type { Opened, RepoState } from "$lib/api";
import { revisionFilterFor } from "$lib/changes/state.svelte";
import { Failure } from "$lib/failure";
import { RepoSession } from "$lib/repo/session.svelte";
import { mkOpened, repoState } from "$lib/test/fixtures";
import { mockCommands } from "$lib/test/ipc";

const opened = (graphVersion = 0) => mkOpened({ graphVersion });

const state = (branch: string, undo: string | null = null, read = 0) =>
  repoState({ read, undo, status: { root: "C:/work/repo", head: { kind: "branch", name: branch }, entries: [] } });

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

describe("RepoSession", () => {
  it("shows the state a write answers with, and drops an older one that arrives after it", async () => {
    const calls = mockCommands({});
    const session = new RepoSession();

    await session.present({ ...opened(), state: state("newer", null, 2) });
    await session.present({ ...opened(), state: state("older", null, 1) });

    expect(session.status?.head).toMatchObject({ name: "newer" });
    expect(session.revision).toBe(1);
    expect(calls).toEqual([]);
  });

  it("keeps the status object while the files are the same, so the lists don't redraw", async () => {
    mockCommands({});
    const session = new RepoSession();
    await session.present({ ...opened(), state: state("main", null, 1) });
    const first = session.status;

    await session.present({ ...opened(), state: state("main", null, 2) });
    expect(session.status).toBe(first);
    expect(session.revision).toBe(2);

    await session.present({ ...opened(), state: state("other", null, 3) });
    expect(session.status?.head).toMatchObject({ name: "other" });
  });

  it("calls the hooks around each shown read, the old state still in place before", async () => {
    mockCommands({ repo_state: () => state("main") });
    const seen: string[] = [];
    const session = new RepoSession({
      before: () => seen.push(`before:${session.status?.head.kind ?? "none"}`),
      after: () => seen.push(`after:${session.revision}`),
    });
    await session.present(opened());
    expect(seen).toEqual(["before:none", "after:1"]);
  });

  it("runs queued tasks one after another, reporting the notice or the error", async () => {
    mockCommands({ open_repo: () => opened(), repo_state: () => state("main") });
    const session = new RepoSession();
    await session.load("C:/work/repo");

    const order: string[] = [];
    const gate = deferred<void>();
    const first = session.task("First…", async () => {
      await gate.promise;
      order.push("first");
      return "First done";
    });
    const second = session.task("Second…", async () => {
      order.push("second");
      throw new Error("nope");
    });
    expect(session.busy).toBe(true);
    gate.resolve();

    expect(await first).toBe(true);
    expect(await second).toBe(false);
    expect(order).toEqual(["first", "second"]);
    expect(session.notice).toBe("First done");
    expect(session.error?.message).toBe("nope");
    expect(session.busy).toBe(false);
  });

  it("a call holds up no write: it shows on the strip and reports like a task", async () => {
    mockCommands({ open_repo: () => opened(), repo_state: () => state("main") });
    const session = new RepoSession();
    await session.load("C:/work/repo");

    const gate = deferred<void>();
    const order: string[] = [];
    const slow = session.call("Drafting commit message…", async () => {
      await gate.promise;
      order.push("draft");
      return "Drafted";
    });
    expect(session.busy).toBe(false);
    expect(session.activeActivity).toBe("Drafting commit message…");
    await session.task("Staging…", async () => {
      order.push("stage");
    });
    gate.resolve();

    expect(await slow).toBe(true);
    expect(order).toEqual(["stage", "draft"]);
    expect(session.notice).toBe("Drafted");
    expect(session.activeActivity).toBeNull();
    expect(await session.call("Locking…", () => Promise.reject(new Error("locked by JG")))).toBe(false);
    expect(session.error?.message).toBe("locked by JG");
  });

  it("shows the repo after a write and clears the notice when the write names none", async () => {
    mockCommands({ open_repo: () => opened(), repo_state: () => state("main", "Stage a.txt") });
    const session = new RepoSession();
    await session.load("C:/work/repo");
    session.notice = "Fetched";

    expect(await session.write(async () => opened(1), undefined, "Staging…")).toBe(true);
    expect(session.opened?.graphVersion).toBe(1);
    expect(session.lastAction).toBe("Stage a.txt");
    expect(session.notice).toBeNull();
  });

  it("sends a second network task to the backend to queue, and says when one was cancelled", async () => {
    mockCommands({ open_repo: () => opened(), repo_state: () => state("main") });
    const session = new RepoSession();
    await session.load("C:/work/repo");

    const gate = deferred<void>();
    const queued = deferred<string>();
    const pull = session.network("pull", async () => {
      await gate.promise;
      throw new Failure("cancelled", "cancelled");
    });
    const push = session.network("push", () => queued.promise);
    expect(session.fetching?.op).toBe("pull");
    session.progress(1, "push", { phase: "Writing objects", percent: 10, done: 1, total: 10, bytes: null, cancellable: true });
    session.progress(1, null, { phase: "Receiving objects", percent: 40, done: 4, total: 10, bytes: null, cancellable: true });
    expect(session.fetching?.progress?.percent).toBe(40);

    gate.resolve();
    await pull;
    expect(session.notice).toBe("Pull cancelled");
    expect(session.fetching).toMatchObject({ op: "push", progress: { percent: 10 } });

    queued.resolve("Pushed");
    expect(await push).toBe(true);
    expect(session.fetching).toBeNull();
    expect(session.notice).toBe("Pushed");
    expect(session.error).toBeNull();
  });

  it("offers a failed network action again, until another error shows", async () => {
    mockCommands({ open_repo: () => opened(), repo_state: () => state("main") });
    const session = new RepoSession();
    await session.load("C:/work/repo");
    let online = false;
    const push = vi.fn(async () => {
      if (!online) {
        throw "Could not resolve host: github.com";
      }
      return "Pushed";
    });

    await session.network("push", push);
    expect(session.retry?.label).toBe("Retry push");
    online = true;
    session.retry?.run();
    await vi.waitFor(() => expect(session.notice).toBe("Pushed"));
    expect(push).toHaveBeenCalledTimes(2);
    expect(session.retry).toBeNull();

    online = false;
    await session.network("push", push);
    session.error = new Failure("something else");
    expect(session.retry).toBeNull();
  });

  it("keeps a rebuild label until a rebuilt graph is shown, whichever read brings it", async () => {
    mockCommands({ open_repo: () => opened(), repo_state: () => state("main"), refresh_repo: () => opened() });
    const session = new RepoSession();
    await session.load("C:/work/repo");

    session.awaitRebuild("Ordering history by ancestry…");
    await session.outsideChange(1);
    expect(session.rebuilding).toBe("Ordering history by ancestry…");

    // A queued write's refresh can be the one that rebuilds.
    await session.write(async () => opened(1), undefined, "Staging…");
    expect(session.rebuilding).toBeNull();
  });

  it("drops the rebuild label when the refresh fails", async () => {
    mockCommands({
      open_repo: () => opened(),
      repo_state: () => state("main"),
      refresh_repo: () => {
        throw "read failed";
      },
    });
    const session = new RepoSession();
    await session.load("C:/work/repo");
    session.awaitRebuild("Ordering history by date…");
    await session.outsideChange(1);
    expect(session.rebuilding).toBeNull();
    expect(session.error?.message).toBe("read failed");
  });

  it("reports a failed open to the tab when nothing is shown yet", async () => {
    mockCommands({
      open_repo: () => {
        throw "not a git repository";
      },
    });
    const session = new RepoSession();
    const onfail = vi.fn();
    await session.load("C:/nowhere", onfail);
    expect(onfail).toHaveBeenCalledWith(new Failure("not a git repository"));
    expect(session.loading).toBe(false);
  });

  describe("a repo that opens before its files are read", () => {
    const opening = () => mkOpened({ state: { ...state("main", null, 1), statusPending: true } });
    const changed = () => {
      const read = state("main", null, 2);
      read.status.entries = [{ path: "a.txt", kind: "tracked", index: null, worktree: "modified" }];
      return mkOpened({ state: read });
    };

    it("shows its history and branch, then its changes", async () => {
      const refresh = deferred<Opened>();
      mockCommands({ open_repo: opening, refresh_repo: () => refresh.promise });
      const session = new RepoSession();
      const loading = session.load("C:/work/repo");
      await vi.waitFor(() => expect(session.refreshing).toBe(true));

      expect(session).toMatchObject({ loading: false, reading: true, unread: false, branchName: "main", refsRevision: 1 });
      expect(session.revision, "nothing that follows the files reads yet").toBe(0);

      refresh.resolve(changed());
      await loading;
      expect(session).toMatchObject({ reading: false, unread: false, refsRevision: 1, revision: 1 });
      expect(session.status?.entries).toHaveLength(1);
    });

    it("says so when its files can't be read, and reads them on another try", async () => {
      let fails = true;
      mockCommands({
        open_repo: opening,
        refresh_repo: () => {
          if (fails) {
            throw "index file corrupt";
          }
          return changed();
        },
      });
      const session = new RepoSession();
      const onfail = vi.fn();
      await session.load("C:/work/repo", onfail);
      expect(session).toMatchObject({ unread: true, error: new Failure("index file corrupt") });
      expect(onfail, "the history stays").not.toHaveBeenCalled();

      fails = false;
      await session.readFiles();
      expect(session).toMatchObject({ unread: false, error: null });
      expect(session.status?.entries).toHaveLength(1);
    });
  });

  it("closes a repo whose open finishes after the tab is gone", async () => {
    const open = deferred<Opened>();
    const calls = mockCommands({ open_repo: () => open.promise, close_repo: () => null });
    const session = new RepoSession();
    const loading = session.load("C:/work/repo");
    session.destroy();
    open.resolve(opened());
    await loading;
    await Promise.resolve();
    expect(calls.map((c) => c.cmd)).toEqual(["open_repo", "close_repo"]);
    expect(session.opened).toBeNull();
  });

  it("a read answering an older graphVersion still shows its status, over the newer graph", async () => {
    mockCommands({
      open_repo: () => opened(3),
      repo_state: () => state("main"),
    });
    const session = new RepoSession();
    await session.load("C:/work/repo");

    await session.present(opened(2));
    expect(session.opened?.graphVersion).toBe(3);
    expect(session.revision).toBe(2);
  });

  it("refs landing during a status read don't throw the status away", async () => {
    const read = deferred<RepoState>();
    let first = true;
    mockCommands({
      open_repo: () => opened(0),
      repo_state: () => {
        if (first) {
          first = false;
          return state("main");
        }
        return read.promise;
      },
    });
    const session = new RepoSession();
    await session.load("C:/work/repo");

    const reading = session.present(opened(1));
    await session.presentRefs(opened(2));
    read.resolve(state("after"));
    await reading;
    expect(session.status?.head).toMatchObject({ name: "after" });
    expect(session.opened?.graphVersion).toBe(2);
  });

  it("queues outsideChange while busy and refreshes once the queue drains", async () => {
    mockCommands({
      open_repo: () => opened(0),
      refresh_repo: () => opened(2),
      repo_state: () => state("main"),
    });
    const session = new RepoSession();
    await session.load("C:/work/repo");

    const gate = deferred<void>();
    const write = session.task("Committing…", async () => {
      await gate.promise;
      return null;
    });
    expect(session.working).toBe("Committing…");

    await session.outsideChange(1);
    expect(session.opened?.graphVersion).toBe(0);

    gate.resolve();
    await write;
    await vi.waitFor(() => expect(session.opened?.graphVersion).toBe(2));
    expect(session.working).toBe("Working…");
  });

  it("closes the new backend repo handle if present throws during load", async () => {
    const calls = mockCommands({
      open_repo: () => opened(0),
      close_repo: () => null,
      repo_state: () => {
        throw "state failed";
      },
    });
    const session = new RepoSession();
    const onfail = vi.fn();
    await session.load("C:/work/repo", onfail);
    await Promise.resolve();
    expect(onfail).toHaveBeenCalledWith(new Failure("state failed"));
    expect(calls.map((c) => c.cmd)).toEqual(["open_repo", "repo_state", "close_repo"]);
  });

  it("auto-clears notices after timeout and tracks concurrent activities", async () => {
    vi.useFakeTimers();
    try {
      const session = new RepoSession();
      session.notice = "Saved";
      expect(session.notice).toBe("Saved");
      await vi.advanceTimersByTimeAsync(6000);
      expect(session.notice).toBeNull();

      const gate = deferred<number>();
      const res = session.activity("Reading…", () => gate.promise);
      expect(session.activeActivity).toBe("Reading…");
      gate.resolve(42);
      expect(await res).toBe(42);
      expect(session.activeActivity).toBeNull();
      session.destroy();
    } finally {
      vi.useRealTimers();
    }
  });

  it("presentRefs updates opened and refsRevision without calling repo_state or bumping revision", async () => {
    const calls = mockCommands({ open_repo: () => opened(0), repo_state: () => state("main") });
    const session = new RepoSession();
    await session.load("C:/work/repo");
    const callsBefore = calls.length;

    await session.presentRefs(opened(1));

    expect(calls.slice(callsBefore)).toEqual([]);
    expect(session.opened?.graphVersion).toBe(1);
    expect(session.refsRevision).toBe(2);
    expect(session.revision).toBe(1);
  });

  it("shows outside changes during a fetch or push, which move no file", async () => {
    const calls = mockCommands({
      open_repo: () => opened(0),
      refresh_repo: () => opened(2),
      repo_state: () => state("main"),
    });
    const session = new RepoSession();
    await session.load("C:/work/repo");
    for (const op of ["fetch", "push"] as const) {
      const gate = deferred<void>();
      const net = session.network(op, async () => {
        await gate.promise;
        return "Done";
      });

      await session.outsideChange(1);
      gate.resolve();
      await net;
    }
    expect(calls.filter((c) => c.cmd === "refresh_repo")).toHaveLength(2);
  });

  it("defers outsideChange during a pull and refreshes once it ends", async () => {
    const calls = mockCommands({
      open_repo: () => opened(0),
      refresh_repo: () => opened(2),
      repo_state: () => state("main"),
    });
    const session = new RepoSession();
    await session.load("C:/work/repo");

    const gate = deferred<void>();
    const net = session.network("pull", async () => {
      await gate.promise;
      return "Pulled";
    });

    await session.outsideChange(1);
    expect(calls.some((c) => c.cmd === "refresh_repo")).toBe(false);

    gate.resolve();
    await net;
    await vi.waitFor(() => expect(session.opened?.graphVersion).toBe(2));
    expect(calls.filter((c) => c.cmd === "refresh_repo")).toHaveLength(1);
  });

  it("is busy while a pull waits behind another network run", async () => {
    mockCommands({ open_repo: () => opened(), repo_state: () => state("main") });
    const session = new RepoSession();
    await session.load("C:/work/repo");
    const gate = deferred<string>();
    const fetch = session.network("fetch", () => gate.promise);
    expect(session.busy).toBe(false);
    const pull = session.network("pull", () => gate.promise);
    expect(session.busy).toBe(true);
    gate.resolve("done");
    await Promise.all([fetch, pull]);
    expect(session.busy).toBe(false);
  });

  it("a stage that finds refs moved outside reads the ref-based panels again", async () => {
    mockCommands({ open_repo: () => opened(0), repo_state: () => state("main") });
    const session = new RepoSession();
    await session.load("C:/work/repo");
    const refs = session.refsRevision;
    await session.writeStatus(async () => opened(0), undefined, "Staging…");
    expect(session.refsRevision).toBe(refs);
    await session.writeStatus(async () => opened(1), undefined, "Staging…");
    expect(session.refsRevision).toBe(refs + 1);
  });

  it("reads the ref-based panels again only when an outside change moved refs", async () => {
    let next: Opened = opened(0);
    mockCommands({ open_repo: () => opened(0), refresh_repo: () => next, repo_state: () => state("main") });
    const session = new RepoSession();
    await session.load("C:/work/repo");
    const refs = session.refsRevision;

    await session.outsideChange(1);
    expect(session.refsRevision).toBe(refs);
    expect(session.revision).toBe(2);

    next = { ...opened(0), refsMoved: true };
    await session.outsideChange(1);
    expect(session.refsRevision).toBe(refs + 1);

    next = opened(1);
    await session.outsideChange(1);
    expect(session.refsRevision).toBe(refs + 2);
  });

  it("a change while hidden is read once, when the tab shows", async () => {
    const calls = mockCommands({ open_repo: () => opened(0), refresh_repo: () => opened(0), repo_state: () => state("main") });
    const session = new RepoSession();
    await session.load("C:/work/repo");

    session.changedWhileHidden(1);
    session.changedWhileHidden(1);
    expect(calls.some((c) => c.cmd === "refresh_repo")).toBe(false);

    session.shown();
    session.shown();
    expect(session.refreshing).toBe(true);
    await vi.waitFor(() => expect(session.refreshing).toBe(false));
    expect(calls.filter((c) => c.cmd === "refresh_repo")).toHaveLength(1);
  });

  it("shows outside changes while LFS files download", async () => {
    mockCommands({
      open_repo: () => opened(0),
      refresh_repo: () => opened(2),
      repo_state: () => state("main"),
    });
    const session = new RepoSession();
    await session.load("C:/work/repo");
    const gate = deferred<void>();
    const net = session.network("lfs", async () => {
      await gate.promise;
      return "Downloaded";
    });

    await session.outsideChange(1);
    expect(session.opened?.graphVersion).toBe(2);

    gate.resolve();
    await net;
  });

  it("forgets revision filters when the session is destroyed", async () => {
    mockCommands({
      open_repo: () => opened(0),
      close_repo: () => null,
      repo_state: () => state("main"),
    });
    const session = new RepoSession();
    await session.load("C:/work/repo");
    const filter = revisionFilterFor(1);
    filter.text = "player";

    session.destroy();

    const next = revisionFilterFor(1);
    expect(next).not.toBe(filter);
    expect(next.text).toBe("");
  });
});
