import { describe, expect, it } from "vitest";
import { bestMatches, fuzzyScore } from "./fuzzy";

const find = (items: string[], query: string) => bestMatches(items, (i) => fuzzyScore(i, query));

describe("fuzzy search", () => {
  it("puts a name that starts with it first, then one holding it, then its letters in order", () => {
    expect(find(["pick up shells", "git push", "Push branch"], "push")).toEqual(["Push branch", "git push", "pick up shells"]);
  });

  it("takes letters from the starts of words, never from their middles", () => {
    expect(find(["Merge branch into HEAD…", "Team blobs"], "mb")).toEqual(["Merge branch into HEAD…"]);
    expect(find(["Merge branch into HEAD…"], "mebr")).toHaveLength(1);
    expect(find(["Merge branch into HEAD…"], "merge into")).toHaveLength(1);
    expect(find(["Merge branch into HEAD…"], "camera")).toEqual([]);
    expect(find(["CameraRig.cs", "camerarig"], "cr")).toEqual(["CameraRig.cs"]);
  });

  it("prefers the starts of more words", () => {
    expect(find(["Main base", "Make a branch"], "mab")).toEqual(["Make a branch", "Main base"]);
  });

  it("finds a match whose first letters could start in several places", () => {
    expect(find(["branch base"], "bba")).toEqual(["branch base"]);
  });

  it("drops what doesn't fit, and keeps everything in its order for an empty search", () => {
    expect(find(["fetch", "pull"], "xyz")).toEqual([]);
    expect(find(["fetch", "pull"], "  ")).toEqual(["fetch", "pull"]);
  });
});
