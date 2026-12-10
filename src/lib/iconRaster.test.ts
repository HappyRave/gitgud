import { describe, expect, it } from "vitest";
import type { FittedIcon } from "$lib/iconFit";
import { inkEdges, inkRows } from "$lib/iconRaster";

const icon = (d: string, evenodd = false): FittedIcon => ({ w: 12, h: 12, stroke: 1, parts: [{ d, evenodd }] });

describe("inkEdges", () => {
  it("reads whole rows as whole edges", () => {
    expect(inkEdges([0, 1, 1, 0])).toEqual({ top: 1, bottom: 3 });
  });

  it("puts a half-covered edge row's edge halfway into it", () => {
    expect(inkEdges([0, 0.5, 1, 0.25])).toEqual({ top: 1.5, bottom: 3.25 });
  });

  it("ignores faint bleed and empty profiles", () => {
    expect(inkEdges([0.05, 1, 0.05])).toEqual({ top: 1, bottom: 2 });
    expect(inkEdges([0, 0.02])).toBeNull();
  });
});

describe("inkRows", () => {
  it("measures a pixel-aligned rectangle exactly", () => {
    expect(inkRows(icon("M2 3L9 3L9 7L2 7Z"))).toEqual({ top: 3, bottom: 7 });
  });

  it("reads an edge that cuts a row in half", () => {
    expect(inkRows(icon("M2 3.5L9 3.5L9 7L2 7Z"))).toEqual({ top: 3.5, bottom: 7 });
  });

  it("unites overlapping shapes under a non-zero fill and cuts holes under even-odd", () => {
    expect(inkRows(icon("M2 2L9 2L9 4L2 4ZM2 3L9 3L9 8L2 8Z"))).toEqual({ top: 2, bottom: 8 });
    const ring = "M1 1L11 1L11 11L1 11ZM3 3L9 3L9 9L3 9Z";
    expect(inkRows(icon(ring, true))).toEqual({ top: 1, bottom: 11 });
  });

  it("fails loudly on an icon that inks nothing", () => {
    expect(() => inkRows(icon("M2 2L9 2Z"))).toThrow(/inks no pixel/);
  });
});
