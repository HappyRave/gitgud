import { describe, expect, it } from "vitest";
import { glyphPieces, ICONS } from "./icons";

describe("glyphPieces", () => {
  it("draws glyphs as icons and keeps the rest as text", () => {
    expect(glyphPieces("Ctrl+↵")).toEqual([{ text: "Ctrl+" }, { icon: "kEnter" }]);
    expect(glyphPieces("Shift+⌫ discard")).toEqual([{ text: "Shift+" }, { icon: "kBackspace" }, { text: " discard" }]);
    expect(glyphPieces("reworded, ⚠ conflict")).toEqual([{ text: "reworded, " }, { icon: "warning" }, { text: " conflict" }]);
  });

  it("reads ↑↓ as one icon, and counts keep their numbers", () => {
    expect(glyphPieces("Alt+↑↓")).toEqual([{ text: "Alt+" }, { icon: "kUpDown" }]);
    expect(glyphPieces("↑1 ↓2")).toEqual([{ icon: "kUp" }, { text: "1 " }, { icon: "kDown" }, { text: "2" }]);
    expect(glyphPieces("Alt+← / Alt+→")).toEqual([{ text: "Alt+" }, { icon: "kLeft" }, { text: " / Alt+" }, { icon: "kRight" }]);
  });

  it("leaves plain text alone", () => {
    expect(glyphPieces("Ctrl+K")).toEqual([{ text: "Ctrl+K" }]);
    expect(glyphPieces("")).toEqual([]);
  });
});

describe("ICONS", () => {
  it("draws every icon inside its box", () => {
    for (const [name, icon] of Object.entries(ICONS)) {
      for (const part of icon.parts) {
        const numbers = part.d.match(/-?\d+(\.\d+)?/g)?.map(Number) ?? [];
        expect(numbers.length, name).toBeGreaterThan(0);
        expect(part.d.startsWith("M"), name).toBe(true);
        expect(Math.max(...numbers.filter((n) => n > 0)), name).toBeLessThanOrEqual(icon.box);
      }
    }
  });
});
