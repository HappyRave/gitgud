import { describe, expect, it } from "vitest";
import type { Progress } from "$lib/api";
import { formatEta, taskFraction, taskText } from "$lib/taskProgress";

const GB = 1024 ** 3;
const MB = 1024 ** 2;

const step = (phase: string): Progress => ({ phase, percent: 0, done: 0, total: 0, bytes: null, cancellable: false });

describe("taskText", () => {
  it("names the verb alone before any step", () => {
    expect(taskText("Pulling", null)).toBe("Pulling…");
    const counted = { phase: "Receiving objects", percent: 45, done: 45, total: 100, bytes: null, cancellable: false };
    expect(taskText("Fetch", counted)).toBe("Fetch · Receiving objects 45% (45 / 100)");
    expect(taskText("Fetch", counted, false)).toBe("Fetch · Receiving objects (45 / 100)");
  });

  it("names a step with nothing to count", () => {
    expect(taskText("Pulling", step("Saving undo snapshot"))).toBe("Pulling · Saving undo snapshot…");
  });

  it("shows git's counts", () => {
    const p: Progress = { phase: "Receiving objects", percent: 42, done: 42, total: 100, bytes: null, cancellable: false };
    expect(taskText("Fetching", p)).toBe("Fetching · Receiving objects 42% (42 / 100)");
  });

  it("shows an LFS download's bytes, files, speed and time left", () => {
    const p: Progress = {
      phase: "Downloading LFS files",
      percent: 48,
      done: 12,
      total: 36,
      bytes: { done: 2.9 * GB, total: 6 * GB, perSec: 31 * MB, etaSecs: 100 },
      cancellable: false,
    };
    expect(taskText("Pulling", p)).toBe(
      "Pulling · Downloading LFS files · 2.9 GB / 6.0 GB · 12 / 36 files · 31 MB/s · 2 min left",
    );
  });

  it("leaves out what it doesn't know yet", () => {
    const p: Progress = {
      phase: "Downloading LFS files",
      percent: 0,
      done: 0,
      total: 0,
      bytes: { done: 5 * MB, total: 0, perSec: 0, etaSecs: null },
      cancellable: false,
    };
    expect(taskText("Pulling", p)).toBe("Pulling · Downloading LFS files · 5.0 MB");
  });
});

describe("formatEta", () => {
  it("reads in seconds, minutes, then hours", () => {
    expect(formatEta(0.4)).toBe("1 s left");
    expect(formatEta(45)).toBe("45 s left");
    expect(formatEta(185)).toBe("3 min left");
    expect(formatEta(3600)).toBe("1 h left");
    expect(formatEta(4800)).toBe("1 h 20 min left");
  });
});

describe("taskFraction", () => {
  it("sweeps for steps without counts, fills for counted ones", () => {
    expect(taskFraction(null)).toBeNull();
    expect(taskFraction(step("Updating files"))).toBeNull();
    expect(taskFraction({ phase: "Receiving objects", percent: 40, done: 4, total: 10, bytes: null, cancellable: false })).toBe(0.4);
    expect(
      taskFraction({
        phase: "Downloading LFS files",
        percent: 25,
        done: 0,
        total: 0,
        bytes: { done: 1, total: 4, perSec: 0, etaSecs: null },
        cancellable: false,
      }),
    ).toBe(0.25);
  });

  it("sweeps while a counted step is still at 0, instead of an empty bar", () => {
    expect(taskFraction({ phase: "Receiving objects", percent: 0, done: 0, total: 1234, bytes: null, cancellable: false })).toBeNull();
    expect(
      taskFraction({
        phase: "Downloading LFS files",
        percent: 0,
        done: 0,
        total: 3,
        bytes: { done: 0, total: 4096, perSec: 0, etaSecs: null },
        cancellable: false,
      }),
    ).toBeNull();
  });
});
