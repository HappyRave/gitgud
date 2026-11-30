import { afterEach, describe, expect, it, vi } from "vitest";
import type { Overlap, OverlapFile } from "$lib/api";
import { OverlapWatch, RADAR_DELAY_MS } from "$lib/overlap/watch.svelte";
import { mockCommands } from "$lib/test/ipc";

const file = (path: string, risk: OverlapFile["risk"] = "wontMerge", newestCommit = "c1"): OverlapFile => ({
  path,
  risk,
  on: "origin/main",
  trunk: false,
  authors: ["Ana"],
  commits: 1,
  newest: 0,
  newestCommit,
  dirty: true,
});

describe("OverlapWatch", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("reads after the settle delay, tells each won't-merge file once, and keeps it while still there", async () => {
    vi.useFakeTimers();
    let next: Overlap = { against: ["origin/main"], files: [file("a.png"), file("b.cs", "mayConflict")] };
    const calls = mockCommands({ overlap: () => next, notify: () => null });
    const watch = new OverlapWatch();

    watch.schedule(1, () => "C:/work/repo");
    await vi.advanceTimersByTimeAsync(RADAR_DELAY_MS);
    expect(watch.radar?.files).toHaveLength(2);
    expect(watch.headsUp.map((f) => f.path)).toEqual(["a.png"]);

    watch.dismiss();
    watch.schedule(1, () => "C:/work/repo");
    await vi.advanceTimersByTimeAsync(RADAR_DELAY_MS);
    expect(watch.headsUp).toEqual([]);

    next = { against: ["origin/main"], files: [file("a.png", "wontMerge", "c2")] };
    watch.schedule(1, () => "C:/work/repo");
    await vi.advanceTimersByTimeAsync(RADAR_DELAY_MS);
    expect(watch.headsUp.map((f) => f.newestCommit)).toEqual(["c2"]);
    expect(calls.filter((c) => c.cmd === "overlap")).toHaveLength(3);
  });

  it("a newer schedule cancels the pending read, and another repo starts over", async () => {
    vi.useFakeTimers();
    const calls = mockCommands({ overlap: () => ({ against: [], files: [file("a.png")] }), notify: () => null });
    const watch = new OverlapWatch();

    const cancel = watch.schedule(1, () => "C:/work/repo");
    cancel();
    watch.schedule(1, () => "C:/work/repo");
    await vi.advanceTimersByTimeAsync(RADAR_DELAY_MS);
    expect(calls.filter((c) => c.cmd === "overlap")).toHaveLength(1);
    expect(watch.headsUp).toHaveLength(1);

    watch.schedule(2, () => "C:/work/other");
    expect(watch.headsUp).toEqual([]);
    expect(watch.radar).toBeNull();
  });
});
