import { describe, expect, it } from "vitest";
import type { RefLabel } from "$lib/api";
import { fitLabels, midCut } from "./labels";

const branch = (name: string, current = false): RefLabel => ({ kind: "branch", name, current });
const remote = (name: string): RefLabel => ({ kind: "remote", name });

describe("midCut", () => {
  it("keeps a name that fits and both ends of one that doesn't", () => {
    expect(midCut("main", 10)).toBe("main");
    const cut = midCut("bugfix/JIRA-10482-player-falls-through-terrain", 20);
    expect(cut).toHaveLength(20);
    expect(cut).toMatch(/^bugfix\/JIR.*…-terrain$/);
  });
});

describe("fitLabels", () => {
  it("shows every label whole when the row has room", () => {
    const { shown, more } = fitLabels([remote("origin/main"), branch("main", true)], 700);
    expect(shown.map((s) => s.text)).toEqual(["main", "origin/main"]);
    expect(more).toEqual([]);
  });

  it("cuts the first label and counts the others when it hasn't", () => {
    const labels = [branch("bugfix/JIRA-10482-player-falls-through-terrain"), branch("feature/outboard-engine-thrust")];
    const { shown, more } = fitLabels(labels, 300);
    expect(shown).toHaveLength(1);
    expect(shown[0].text).toContain("…");
    expect(more).toEqual([labels[1]]);
  });

  it("leaves the message 40 % of the row, whatever the names", () => {
    for (const width of [240, 300, 480, 900]) {
      const { shown, more } = fitLabels([branch("x".repeat(80), true), branch("y".repeat(40)), remote("origin/z")], width);
      const used = shown.reduce((w, s) => w + s.text.length * 6.4 + 17 + (s.label.kind === "branch" && s.label.current ? 14 : 0), 0) + (more.length ? 30 : 0);
      expect(used).toBeLessThanOrEqual(width * 0.6);
    }
  });

  it("puts the checked-out branch first", () => {
    expect(fitLabels([branch("feature/a"), branch("main", true)], 120).shown[0].text).toBe("main");
  });
});
