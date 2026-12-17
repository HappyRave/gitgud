import { describe, expect, it } from "vitest";
import type { Job } from "$lib/api";
import { clock, duration, jobLine, ordered, percentText, stripView } from "./strip";

let next = 1;
function job(over: Partial<Job> = {}): Job {
  return {
    id: next++,
    repo: 1,
    root: "C:/r",
    kind: "fetch",
    title: "Fetch",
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

const progress = (percent: number) => ({ phase: "Receiving objects", percent, done: percent, total: 100, bytes: null, cancellable: true });

describe("stripView", () => {
  it("is empty with nothing live and no pinned failure", () => {
    expect(stripView([job({ state: "done", endedAt: 1 }), job({ state: "failed", background: true })], 1)).toBeNull();
  });

  it("leads with the shown repo's running job, yours before background ones", () => {
    const other = job({ repo: 2, title: "Pull" });
    const bg = job({ repo: 1, background: true, title: "Auto fetch" });
    const mine = job({ repo: 1, title: "Push", progress: progress(40) });
    const view = stripView([other, bg, mine], 1)!;
    expect(view.lead).toBe(mine);
    expect(view.bars).toEqual([0.4, null, null]);
    expect(view.others).toBe(2);
  });

  it("falls back to any running job, then a queued one", () => {
    const other = job({ repo: 2 });
    expect(stripView([other], 1)!.lead).toBe(other);
    const queued = job({ state: "queued", waiting: "waiting for a slot" });
    const view = stripView([queued], 1)!;
    expect(view.lead).toBe(queued);
    expect(view.bars).toEqual([]);
  });

  it("stacks at most three bars", () => {
    const jobs = [job(), job(), job(), job(), job()];
    expect(stripView(jobs, 1)!.bars).toHaveLength(3);
    expect(stripView(jobs, 1)!.others).toBe(4);
  });

  it("counts your failures until dismissed and shows the newest when nothing runs", () => {
    const older = job({ state: "failed", endedAt: 1, title: "Push main" });
    const newer = job({ state: "failed", endedAt: 2, title: "Pull" });
    const view = stripView([older, newer], 1)!;
    expect(view.lead).toBe(newer);
    expect(view.failed).toBe(true);
    expect(view.bars).toEqual([]);
    expect(view.others).toBe(1);
    const running = job();
    expect(stripView([older, running], 1)).toMatchObject({ lead: running, failed: true, others: 1 });
  });
});

describe("ordered", () => {
  it("lists live jobs oldest first, then ended ones newest first", () => {
    const a = job({ id: 10, state: "done", endedAt: 5 });
    const b = job({ id: 11, state: "running" });
    const c = job({ id: 12, state: "failed", endedAt: 9 });
    const d = job({ id: 13, state: "queued" });
    expect(ordered([a, b, c, d]).map((j) => j.id)).toEqual([11, 13, 12, 10]);
  });
});

describe("jobLine", () => {
  it("says what a job does in each state", () => {
    expect(jobLine(job({ state: "queued", title: "Push main", waiting: "after Pull origin/main" }))).toBe(
      "Push main · after Pull origin/main",
    );
    expect(jobLine(job({ title: "Fetch", progress: progress(45) }))).toBe("Fetch · Receiving objects (45 / 100)");
    expect(jobLine(job({ state: "failed", title: "Push main", error: "rejected\nhint: pull first" }))).toBe(
      "Push main failed · rejected",
    );
    expect(jobLine(job({ state: "cancelled", title: "Push", error: "Skipped: Pull didn't finish" }))).toBe(
      "Push · Skipped: Pull didn't finish",
    );
  });
});

describe("formatting", () => {
  it("formats percent, clock and durations", () => {
    expect(percentText(job({ progress: progress(36) }))).toBe("36%");
    expect(percentText(job())).toBe("");
    expect(clock(42_000)).toBe("0:42");
    expect(clock(3_723_000)).toBe("1:02:03");
    expect(duration(820)).toBe("820 ms");
    expect(duration(4_100)).toBe("4.1 s");
    expect(duration(125_000)).toBe("2 min 5 s");
  });
});
