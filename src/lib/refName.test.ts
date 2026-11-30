import { describe, expect, it } from "vitest";
import { validRefName } from "./refName";

describe("validRefName", () => {
  it.each(["main", "feature/my-change", "v1.0.0", "fix_42", "a.b/c-d", "release/2026.11"])("accepts %s", (name) => {
    expect(validRefName(name)).toBe(true);
  });

  it.each([
    "",
    "@",
    "-x",
    "/x",
    "x/",
    "a b",
    "a\tb",
    "a..b",
    "a~1",
    "a^",
    "a:b",
    "a?",
    "a*",
    "a[b",
    "a\\b",
    "a@{1}",
    "a//b",
    "x.",
    ".hidden",
    "a/.b",
    "x.lock",
    "a.lock/b",
  ])("refuses %j", (name) => {
    expect(validRefName(name)).toBe(false);
  });
});
