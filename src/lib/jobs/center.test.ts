import { afterEach, describe, expect, it, vi } from "vitest";
import type { Job } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import { emit } from "@tauri-apps/api/event";
import { JobCenter } from "./center.svelte";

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

describe("JobCenter", () => {
  it("forgets the ended jobs the backend drops, and only those", async () => {
    const old = job({ state: "done", endedAt: 1 });
    const kept = job({ state: "done", endedAt: 2 });
    const live = job();
    mockCommands({ jobs_list: () => [old, kept, live] });
    const center = new JobCenter();
    const stop = await center.follow();
    await emit("jobs-dropped", [old.id, live.id]);
    await vi.waitFor(() => expect(center.jobs.map((j) => j.id).sort()).toEqual([kept.id, live.id].sort()));
    stop();
  });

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
