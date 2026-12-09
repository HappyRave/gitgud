import { afterEach, describe, expect, it, vi } from "vitest";
import type { Job } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import { JobCenter, KEEP_BACKGROUND, KEEP_MS, KEEP_USER, keep } from "./center.svelte";

let next = 1;
function job(over: Partial<Job> = {}): Job {
  return {
    id: next++,
    repo: 1,
    root: "C:/work/game",
    kind: "push",
    title: "Push main",
    background: false,
    cancellable: true,
    state: "running",
    waiting: null,
    steps: [],
    progress: null,
    error: null,
    queuedAt: 0,
    startedAt: 0,
    endedAt: null,
    ...over,
  };
}

afterEach(() => vi.restoreAllMocks());

describe("keep", () => {
  it("keeps your failures, then the newest of each kind within a week", () => {
    const now = 10 * KEEP_MS;
    const done = (background: boolean, ago = 1000) => job({ state: "done", background, endedAt: now - ago });
    const ended = [
      job({ state: "failed", endedAt: now - 3 * KEEP_MS }),
      job({ state: "failed", background: true, endedAt: now - KEEP_MS - 1 }),
      done(false, KEEP_MS + 1),
      ...Array.from({ length: KEEP_USER + 1 }, () => done(false)),
      ...Array.from({ length: KEEP_BACKGROUND + 1 }, () => done(true)),
    ];
    const kept = keep(ended, now);
    expect(kept.slice(0, 3)).toEqual([true, false, false]);
    expect(kept.filter((k, i) => k && !ended[i].background).length).toBe(KEEP_USER + 1);
    expect(kept.filter((k, i) => k && ended[i].background).length).toBe(KEEP_BACKGROUND);
  });
});

describe("JobCenter", () => {
  it("notifies a failure of yours while the window isn't focused", async () => {
    const calls = mockCommands({ notify: () => null });
    const focused = vi.spyOn(document, "hasFocus").mockReturnValue(false);
    const center = new JobCenter();
    const push = job();
    center.upsert(push);
    center.upsert({ ...push, state: "failed", endedAt: Date.now(), error: "rejected\nhint: pull first" });
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "notify")?.args).toEqual({
        title: "gitgud · game",
        body: "Push main failed · rejected",
      }),
    );

    const bg = job({ background: true, title: "Auto fetch" });
    center.upsert(bg);
    center.upsert({ ...bg, state: "failed", endedAt: Date.now() });
    focused.mockReturnValue(true);
    const pull = job({ title: "Pull" });
    center.upsert(pull);
    center.upsert({ ...pull, state: "failed", endedAt: Date.now() });
    expect(calls.filter((c) => c.cmd === "notify")).toHaveLength(1);
  });

  it("selects a new job when the open drawer shows none", async () => {
    mockCommands({ jobs_dismiss: () => null });
    const center = new JobCenter();
    center.toggle(true);
    expect(center.selected).toBeNull();
    const fetch = job({ title: "Fetch" });
    center.upsert(fetch);
    expect(center.selected).toBe(fetch.id);
    center.upsert(job({ title: "Push" }));
    expect(center.selected).toBe(fetch.id);
  });

  it("doesn't notify the failures it loads from the history", async () => {
    const calls = mockCommands({
      jobs_list: () => [job({ state: "failed", endedAt: Date.now() - 1000 })],
      notify: () => null,
    });
    vi.spyOn(document, "hasFocus").mockReturnValue(false);
    const center = new JobCenter();
    const stop = await center.follow();
    expect(center.jobs).toHaveLength(1);
    expect(calls.some((c) => c.cmd === "notify")).toBe(false);
    stop();
  });
});
