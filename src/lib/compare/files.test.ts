import { describe, expect, it } from "vitest";
import { compareSides, fileLabels } from "./files";

describe("comparing picked files", () => {
  const head = { at: "head" as const };

  it("labels files by name, by path where names repeat", () => {
    const files = [
      { path: "A/Enemy.prefab", at: head },
      { path: "B/Enemy.prefab", at: head },
      { path: "C/Boss.prefab", at: head },
    ];
    expect(fileLabels(files)).toEqual(["A/Enemy.prefab", "B/Enemy.prefab", "Boss.prefab"]);
  });

  it("puts the first picked file against the chosen one, each side with its own path and version", () => {
    const files = [
      { path: "A/Enemy.prefab", at: { at: "commit" as const, commit: "abc" } },
      { path: "B/Boss.prefab", at: { at: "parent" as const, commit: "abc" } },
      { path: "C/Imp.prefab", at: head },
    ];
    expect(compareSides(files, 2)).toEqual({
      before: { label: "Enemy.prefab", at: { at: "commit", commit: "abc" }, path: "A/Enemy.prefab" },
      after: { label: "Imp.prefab", at: head, path: "C/Imp.prefab" },
    });
  });
});
