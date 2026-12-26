import { describe, expect, it } from "vitest";
import { bestMatches, fuzzyScore } from "./fuzzy";

const find = (items: string[], query: string) => bestMatches(items, (i) => fuzzyScore(i, query));

describe("fuzzy search", () => {
  it("puts a name that starts with it first, then one holding it, then its letters in order", () => {
    expect(find(["pick up shells", "git push", "Push branch"], "push")).toEqual(["Push branch", "git push", "pick up shells"]);
  });

  it("prefers letters that start words", () => {
    expect(fuzzyScore("new branch", "nb")).toBeGreaterThan(fuzzyScore("unable", "nb")!);
  });

  it("drops what doesn't fit, and keeps everything in its order for an empty search", () => {
    expect(find(["fetch", "pull"], "xyz")).toEqual([]);
    expect(find(["fetch", "pull"], "  ")).toEqual(["fetch", "pull"]);
  });
});
