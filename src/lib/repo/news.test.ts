import { describe, expect, it, vi } from "vitest";
import type { LfsLock, Opened, RepoNews } from "$lib/api";
import { LfsFollow } from "$lib/lfs/follow.svelte";
import { OverlapWatch } from "$lib/overlap/watch.svelte";
import { RepoExtras } from "./extras.svelte";
import { showNews } from "./news";
import { RepoSession } from "./session.svelte";

const opened = { id: 7, root: "C:/work/game", rows: 1, graphVersion: 0 } as Opened;
const lock: LfsLock = { id: "1", path: "a.png", owner: "Ada", lockedAt: "now", ours: true };

function view() {
  const session = new RepoSession();
  session.opened = opened;
  session.status = { root: opened.root, head: { kind: "branch", name: "main", id: "a" }, entries: [] } as unknown as RepoSession["status"];
  const extras = new RepoExtras();
  extras.lfs = { installed: true, version: "3.8.1", tracked: true, supportsLocks: true, locksUnsupportedReason: null };
  const shown = { session, extras, watch: new OverlapWatch(), follow: new LfsFollow(), download: vi.fn() };
  const tell = (news: RepoNews) => showNews(news, shown);
  return { ...shown, tell };
}

describe("showNews", () => {
  it("shows the fetched refs without reading the status again, and ignores another repo's", () => {
    const { session, tell } = view();
    tell({ id: 8, kind: "refs", opened: { ...opened, id: 8, graphVersion: 5 } });
    expect(session.opened?.graphVersion).toBe(0);
    tell({ id: 7, kind: "refs", opened: { ...opened, graphVersion: 1 } });
    expect(session.opened?.graphVersion).toBe(1);
    expect(session.revision).toBe(0);
  });

  it("keeps the last locks when the server can't be asked, and shows none once unsupported", () => {
    const { extras, tell } = view();
    tell({ id: 7, kind: "checkingLocks" });
    expect(extras.refreshingLocks).toBe(true);
    tell({ id: 7, kind: "locks", locks: [lock] });
    expect(extras.refreshingLocks).toBe(false);
    tell({ id: 7, kind: "locks", locks: null });
    expect(extras.locks).toEqual([lock]);
    extras.lfs = { ...extras.lfs!, supportsLocks: false };
    expect(extras.locks).toEqual([]);
  });

  it("says what came down for the scenes, and offers a failed download again", () => {
    const { session, download, tell } = view();
    const none = { bytes: 0, files: 0 };
    tell({ id: 7, kind: "followed", followed: { downloaded: { bytes: 2048, files: 1 }, waiting: none, newPacks: [], plan: null } });
    expect(session.notice).toBe("Downloaded 2.0 KB of LFS files for followed scenes");

    tell({ id: 7, kind: "followFailed", error: { kind: "other", message: "could not reach the server" } });
    expect(session.error?.message).toBe("could not reach the server");
    expect(session.retry?.label).toBe("Retry download");
    session.retry?.run();
    expect(download).toHaveBeenCalledOnce();

    session.error = null;
    tell({ id: 7, kind: "followFailed", error: { kind: "cancelled", message: "cancelled" } });
    expect(session.error).toBeNull();
    expect(session.notice).toBe("LFS download cancelled");
  });
});
