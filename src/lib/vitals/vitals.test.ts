import { describe, expect, it } from "vitest";
import type { RepoTraffic } from "$lib/api";
import { job } from "$lib/test/fixtures";
import { vitalsSample } from "$lib/test/vitals";
import { markAt, marksOf } from "./marks";
import { agoText, cpuLevel, lines, memoryTop, nearest, speedTop, toPoints, within } from "./series";
import { totalTraffic, trafficOf } from "./traffic";

const MB = 1024 * 1024;
const cpu = (at: number, value: number) => vitalsSample({ at, cpu: value });
const every2s = (values: number[], from = 0) => values.map((v, i) => cpu(from + i * 2000, v));

describe("series", () => {
  it("warms CPU up above 50% and 85%", () => {
    expect([2, 50, 51, 85, 86].map(cpuLevel)).toEqual(["", "", "hot", "hot", "burn"]);
  });

  it("keeps the samples of a span, both ends included", () => {
    const samples = every2s([1, 2, 3, 4, 5]);
    expect(within(samples, { from: 2000, to: 6000 }).map((s) => s.cpu)).toEqual([2, 3, 4]);
    expect(within(samples, { from: 9000, to: 20_000 })).toEqual([]);
  });

  it("places samples by their time, the newest at the right edge", () => {
    const [line, ...others] = lines([cpu(4000, 10), cpu(10_000, 30)], (s) => s.cpu, { from: 0, to: 10_000 }, 20);
    expect(others).toEqual([]);
    expect(line).toEqual([
      { x: 0.4, value: 10 },
      { x: 1, value: 30 },
    ]);
  });

  it("breaks the line where samples are more than 15 s apart, not at a hidden window's 10 s", () => {
    const samples = [cpu(0, 1), cpu(10_000, 2), cpu(20_000, 3), cpu(36_000, 4), cpu(38_000, 5)];
    const drawn = lines(samples, (s) => s.cpu, { from: 0, to: 38_000 }, 19);
    expect(drawn.map((l) => l.map((p) => p.value))).toEqual([
      [1, 2, 3],
      [4, 5],
    ]);
  });

  it("keeps a one-sample spike in a long range, in few columns", () => {
    const values = Array.from({ length: 1800 }, (_, i) => (i === 777 ? 97 : 1));
    const samples = every2s(values);
    const [line] = lines(samples, (s) => s.cpu, { from: 0, to: 1799 * 2000 }, 112);
    expect(line.length).toBeLessThanOrEqual(115);
    expect(Math.max(...line.map((p) => p.value))).toBe(97);
    expect(line.at(-1)!.x).toBe(1);
    expect(line.every((p, i) => i === 0 || p.x > line[i - 1].x)).toBe(true);
  });

  it("draws in the box, clamped, and a lone sample too", () => {
    expect(toPoints([{ x: 0, value: 0 }, { x: 1, value: 150 }], 100, 12, 100)).toBe("0.0,11.5 100.0,1.5");
    expect(toPoints([{ x: 0.5, value: 50 }], 100, 12, 100).split(" ")).toHaveLength(2);
  });

  it("rounds the tops of the charts up", () => {
    expect([0, 1, 1.5, 11, 60, 120, 700].map((mb) => speedTop(mb * MB) / MB)).toEqual([1, 1, 2, 20, 100, 200, 1000]);
    expect([0, 400, 500, 1000].map((mb) => memoryTop(mb * MB) / MB)).toEqual([512, 512, 1024, 1536]);
  });

  it("reads the nearest sample, and none in a hole", () => {
    const samples = [cpu(0, 1), cpu(2000, 2), cpu(60_000, 3)];
    expect(nearest(samples, 1200)?.cpu).toBe(2);
    expect(nearest(samples, 60_000)?.cpu).toBe(3);
    expect(nearest(samples, 30_000)).toBeNull();
    expect(nearest([], 0)).toBeNull();
  });

  it("says how long ago", () => {
    expect([0, 40_000, 180_000, 200_000].map(agoText)).toEqual(["now", "40 s ago", "3 min ago", "3 min 20 s ago"]);
  });
});

describe("marks", () => {
  const span = { from: 100_000, to: 200_000 };
  const names = (jobs: Parameters<typeof marksOf>[0], root: string | null = "C:/work/repo") => marksOf(jobs, span, root).map((m) => m.name);

  it("marks your jobs however short, background ones from 2 s, and nothing outside the span or still queued", () => {
    expect(
      names([
        job({ id: 1, title: "Commit", kind: "write", startedAt: 150_000, endedAt: 150_100 }),
        job({ id: 2, title: "Quick fetch", background: true, startedAt: 120_000, endedAt: 121_000 }),
        job({ id: 3, title: "Slow fetch", background: true, startedAt: 120_000, endedAt: 123_000 }),
        job({ id: 4, title: "Old", startedAt: 1000, endedAt: 2000 }),
        job({ id: 5, title: "Queued", state: "queued", startedAt: null }),
      ]),
    ).toEqual(["Slow fetch", "Commit"]);
  });

  it("names the repo of a job from elsewhere, whichever way its path is written", () => {
    const at = { startedAt: 150_000, endedAt: 160_000 };
    const jobs = [job({ id: 1, title: "Pull", root: "c:\\Work\\repo", ...at }), job({ id: 2, title: "Push", root: "C:/work/boat", ...at })];
    expect(names(jobs)).toEqual(["Pull", "Push · boat"]);
    expect(names(jobs, null)).toEqual(["Pull · repo", "Push · boat"]);
  });

  it("runs a live job up to now, and answers for the sample right after a short one", () => {
    const marks = marksOf(
      [job({ id: 1, title: "Commit", startedAt: 110_000, endedAt: 110_050 }), job({ id: 2, title: "LFS download", kind: "lfs", startedAt: 180_000 })],
      span,
      "C:/work/repo",
    );
    expect(marks[1]).toMatchObject({ to: 200_000, live: true, color: "var(--c-blue)" });
    expect(markAt(marks, 111_500)?.name).toBe("Commit");
    expect(markAt(marks, 140_000)).toBeNull();
    expect(markAt(marks, 199_000)?.name).toBe("LFS download");
  });
});

describe("traffic", () => {
  const repo = (root: string | null, down: number, up: number): RepoTraffic => ({
    root,
    today: { down, up },
    month: { down: down * 10, up: up * 10 },
    most: null,
  });

  it("finds a repo whatever its case and slashes, and says zero for one that moved nothing", () => {
    const traffic = [repo("C:\\Work\\Boat", 5, 1), repo(null, 9, 0)];
    expect(trafficOf(traffic, "c:/work/boat/").today).toEqual({ down: 5, up: 1 });
    expect(trafficOf(traffic, "C:/work/other").today).toEqual({ down: 0, up: 0 });
  });

  it("adds every repo up, gitgud's own updates included", () => {
    expect(totalTraffic([repo("C:/a", 5, 1), repo(null, 9, 0)])).toEqual({ today: { down: 14, up: 1 }, month: { down: 140, up: 10 } });
  });
});
