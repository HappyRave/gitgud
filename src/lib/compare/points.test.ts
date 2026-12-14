import { describe, expect, it } from "vitest";
import type { Comparison } from "$lib/api";
import { fileSides, imageAt, pointLabel, rev, samePoint, WORKING_COPY } from "./points";

describe("points", () => {
  const c: Comparison = {
    a: "a".repeat(40),
    b: "b".repeat(40),
    base: "c".repeat(40),
    mode: "brings",
    from: "c".repeat(40),
    onlyA: { count: 0, commits: [] },
    onlyB: { count: 0, commits: [] },
    files: [],
  };

  it("takes file versions from the split point and B, or the working copy", () => {
    expect(fileSides(c, rev("main"), rev("Feature"))).toEqual({ from: rev("c".repeat(40)), to: rev("b".repeat(40)) });
    expect(fileSides(c, rev("v1"), WORKING_COPY)).toEqual({ from: rev("c".repeat(40)), to: WORKING_COPY });
    expect(fileSides(c, WORKING_COPY, rev("v1"))).toEqual({ from: WORKING_COPY, to: rev("b".repeat(40)) });
    expect(imageAt(WORKING_COPY)).toEqual({ at: "worktree" });
    expect(imageAt(rev("abc"))).toEqual({ at: "commit", commit: "abc" });
  });

  it("names and compares points", () => {
    expect(pointLabel(WORKING_COPY)).toBe("Working copy");
    expect(pointLabel(rev("origin/main"))).toBe("origin/main");
    expect(samePoint(rev("a"), rev("a"))).toBe(true);
    expect(samePoint(rev("a"), WORKING_COPY)).toBe(false);
  });
});
