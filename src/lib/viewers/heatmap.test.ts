import { describe, expect, it } from "vitest";
import { paintHeatmap } from "./heatmap";

const px = (...rgba: number[]) => new Uint8ClampedArray(rgba);

describe("paintHeatmap", () => {
  it("paints changed pixels by how much, unchanged ones grey", () => {
    const before = px(10, 10, 10, 255, 100, 100, 100, 255);
    const after = px(10, 10, 10, 255, 100, 140, 100, 255);
    const out = new Uint8ClampedArray(8);

    expect(paintHeatmap(before, after, "rgba", 1, out)).toEqual({ changed: 1, maxDelta: 40 });
    expect([...out.slice(0, 4)]).toEqual([3, 3, 3, 255]);
    expect([...out.slice(4)]).toEqual([255, 22, 196, 255]);
  });

  it("measures only the chosen channel, scaled by the gain", () => {
    const before = px(0, 0, 0, 255);
    const after = px(0, 50, 0, 200);
    const out = new Uint8ClampedArray(4);

    expect(paintHeatmap(before, after, "r", 4, out).changed).toBe(0);
    expect(paintHeatmap(before, after, "a", 4, out)).toEqual({ changed: 1, maxDelta: 55 });
    expect(out[1]).toBe(Math.round(Math.min(255, 55 * 4) * 0.55));
    expect(paintHeatmap(before, after, "rgb", 1, out).maxDelta).toBe(50);
  });
});
