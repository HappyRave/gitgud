import { describe, expect, it } from "vitest";
import { prefs } from "$lib/prefs.svelte";
import { changesHeight, clampCommit, clampList, commitListsHeight, MIN_LIST_PX, moveStagedLine, stagedHeight } from "./inspector";

describe("the panes' heights", () => {
  it("start small enough to leave the diff the most room, and follow what was dragged", () => {
    expect([stagedHeight(), changesHeight(), commitListsHeight()]).toEqual([88, 144, 325]);
    prefs.panes.workingStagedHeight = 200;
    expect(stagedHeight()).toBe(200);
  });
});

describe("moveStagedLine", () => {
  const start = { staged: 120, changes: 200 };

  it("trades height with Changes, so the diff stays put", () => {
    expect(moveStagedLine(start, 80, 1000)).toEqual({ staged: 200, changes: 120 });
    expect(moveStagedLine(start, -40, 1000)).toEqual({ staged: 80, changes: 240 });
  });

  it("grows into the diff once Changes is at its floor", () => {
    expect(moveStagedLine(start, 400, 1000)).toEqual({ staged: 520, changes: MIN_LIST_PX });
  });

  it("stops where the diff would get too small, and above the floor", () => {
    expect(moveStagedLine(start, 5000, 600)).toEqual({ staged: 600 - MIN_LIST_PX, changes: MIN_LIST_PX });
    expect(moveStagedLine(start, -5000, 1000)).toEqual({ staged: MIN_LIST_PX, changes: 260 });
  });

  it("gives Changes back what it lent when the drag returns", () => {
    expect(moveStagedLine(start, 0, 1000)).toEqual(start);
  });

  it("keeps both lists within a room that shrank under them", () => {
    const { staged, changes } = moveStagedLine({ staged: 300, changes: 300 }, -10, 400);
    expect(staged + changes).toBeLessThanOrEqual(400);
    expect(staged).toBe(290);
  });
});

describe("clampCommit", () => {
  it("keeps the commit box between its floor and half the inspector", () => {
    expect(clampCommit(10, 800)).toBe(88);
    expect(clampCommit(900, 801)).toBe(400);
    expect(clampCommit(150.6, 800)).toBe(151);
  });
});

describe("clampList", () => {
  it("keeps a list between its floor and what the rest leaves", () => {
    expect(clampList(10, 800, 300)).toBe(MIN_LIST_PX);
    expect(clampList(900, 800, 300)).toBe(500);
    expect(clampList(250.4, 800, 300)).toBe(250);
  });
});
