import { describe, expect, it } from "vitest";
import { wordRanges } from "./markWords";

describe("wordRanges", () => {
  it("finds every word, whatever its case, in each text of the element", () => {
    const root = document.createElement("div");
    root.innerHTML = "<p>Push Remote</p><b>remote remotes</b>";
    const found = wordRanges(root, ["remote", "push"]);
    expect(found.map(String)).toEqual(["Remote", "Push", "remote", "remote"]);
    expect(root.innerHTML).toBe("<p>Push Remote</p><b>remote remotes</b>");
  });

  it("finds nothing without words", () => {
    const root = document.createElement("div");
    root.textContent = "Push";
    expect(wordRanges(root, [])).toEqual([]);
    expect(wordRanges(root, [""])).toEqual([]);
  });
});
