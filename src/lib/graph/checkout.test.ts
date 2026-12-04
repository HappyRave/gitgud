import { describe, expect, it } from "vitest";
import { checkoutLabel, checkoutTarget } from "./checkout";

const commit = "0123456789abcdef0123456789abcdef01234567";

describe("checkout options", () => {
  it("label each kind for the pick menu", () => {
    expect(checkoutLabel({ kind: "switch", branch: "main" })).toBe("Switch to main");
    expect(checkoutLabel({ kind: "track", remote: "origin/topic", local: "topic", taken: false })).toBe("Check out origin/topic as topic");
    expect(checkoutLabel({ kind: "track", remote: "origin/topic", local: "topic", taken: true })).toBe("Check out origin/topic as…");
    expect(checkoutLabel({ kind: "fastForward", branch: "main", remote: "origin/main" })).toBe(
      "Switch to main and fast-forward to origin/main",
    );
    expect(checkoutLabel({ kind: "detach", commit })).toBe("Check out 0123456 (detached HEAD)");
  });

  it("name what lands checked out and the rev it comes from", () => {
    expect(checkoutTarget({ kind: "track", remote: "origin/topic", local: "topic", taken: false })).toEqual({ name: "topic", rev: "origin/topic" });
    expect(checkoutTarget({ kind: "fastForward", branch: "main", remote: "origin/main" })).toEqual({ name: "main", rev: "origin/main" });
    expect(checkoutTarget({ kind: "detach", commit })).toEqual({ name: "0123456", rev: commit });
  });
});
