import { describe, expect, it } from "vitest";
import { fitPieces } from "./fitPieces";

/** A line of two 100 px children; each step taken gives 40 px back. */
function setup(room: { px: number }) {
  const box = document.createElement("div");
  const line = document.createElement("div");
  Object.defineProperty(box, "clientWidth", { get: () => room.px });
  for (let i = 0; i < 2; i++) {
    const child = document.createElement("span");
    Object.defineProperty(child, "scrollWidth", { get: () => 100 - (i ? 0 : 40 * line.dataset.fit!.split(" ").filter(Boolean).length) });
    line.append(child);
  }
  box.append(line);
  return line;
}

const changed = async (line: HTMLElement) => {
  line.append("");
  await Promise.resolve();
};

describe("fitPieces", () => {
  it("leaves out only as many pieces as it must, and all of them at most", () => {
    for (const [px, fit] of [
      [200, ""],
      [199, "1"],
      [120, "1 2"],
      [10, "1 2"],
    ] as const) {
      const line = setup({ px });
      fitPieces(2)(line);
      expect(line.dataset.fit).toBe(fit);
    }
  });

  it("brings a piece back only with room to spare", async () => {
    const room = { px: 199 };
    const line = setup(room);
    fitPieces(2)(line);
    room.px = 210;
    await changed(line);
    expect(line.dataset.fit).toBe("1");
    room.px = 224;
    await changed(line);
    expect(line.dataset.fit).toBe("");
  });
});
