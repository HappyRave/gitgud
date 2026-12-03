import { describe, expect, it } from "vitest";
import { bodyLayout, foldsDiff, settleLayout } from "./windowFit";

describe("bodyLayout", () => {
  it("keeps three panes down to 760 px", () => {
    expect(bodyLayout(1280, 800)).toBe("full");
    expect(bodyLayout(760, 240)).toBe("full");
  });

  it("turns the sidebar into a drawer below 760 px", () => {
    expect(bodyLayout(759, 800)).toBe("drawer");
    expect(bodyLayout(600, 240)).toBe("drawer");
  });

  it("stacks a narrow window at least 400 px tall", () => {
    expect(bodyLayout(599, 400)).toBe("stack");
    expect(bodyLayout(340, 900)).toBe("stack");
  });

  it("switches panes in a narrow, short window", () => {
    expect(bodyLayout(599, 399)).toBe("switch");
    expect(bodyLayout(340, 240)).toBe("switch");
  });
});

describe("settleLayout", () => {
  it("takes the plain layout at first and whenever the window folds further", () => {
    expect(settleLayout(null, 700, 800)).toBe("drawer");
    expect(settleLayout("full", 759, 800)).toBe("drawer");
    expect(settleLayout("full", 500, 300)).toBe("switch");
  });

  it("unfolds only with 24 px to spare", () => {
    expect(settleLayout("drawer", 760, 800)).toBe("drawer");
    expect(settleLayout("drawer", 783, 800)).toBe("drawer");
    expect(settleLayout("drawer", 784, 800)).toBe("full");
    expect(settleLayout("switch", 500, 400)).toBe("switch");
    expect(settleLayout("switch", 500, 424)).toBe("stack");
    expect(settleLayout("stack", 610, 800)).toBe("stack");
    expect(settleLayout("stack", 624, 800)).toBe("drawer");
  });

  it("steps back as far as the slack allows", () => {
    expect(settleLayout("switch", 1000, 800)).toBe("full");
    expect(settleLayout("switch", 770, 800)).toBe("drawer");
  });
});

describe("foldsDiff", () => {
  it("folds the diff below 560 px tall", () => {
    expect(foldsDiff("full", 560)).toBe(false);
    expect(foldsDiff("full", 559)).toBe(true);
    expect(foldsDiff("switch", 300)).toBe(true);
  });

  it("always folds it when stacked", () => {
    expect(foldsDiff("stack", 1200)).toBe(true);
  });
});
