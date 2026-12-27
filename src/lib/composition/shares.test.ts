import { describe, expect, it } from "vitest";
import type { CompositionShare } from "$lib/api";
import { kindSlices, languageSlices, percentText } from "./shares";

const share = (name: string, bytes: number, files = 1): CompositionShare => ({ name, bytes, files });
const names = (slices: { name: string }[]) => slices.map((s) => s.name);
const colors = (slices: { color: string }[]) => slices.map((s) => s.color.slice("var(--c-".length, -1));

describe("languageSlices", () => {
  it("names the biggest three and adds the rest up as Other", () => {
    const slices = languageSlices([
      share("Rust", 50),
      share("TypeScript", 30),
      share("Svelte", 15),
      share("Lua", 3, 2),
      share("Ruby", 2, 5),
    ]);
    expect(names(slices)).toEqual(["Rust", "TypeScript", "Svelte", "Other"]);
    expect(colors(slices)).toEqual(["orange", "blue", "pink", "rest"]);
    expect(slices.at(-1)).toMatchObject({ bytes: 5, files: 7, percent: 5 });
  });

  it("puts languages under 1 % in Other, but names one that would be alone there", () => {
    expect(names(languageSlices([share("C#", 995), share("HLSL", 3), share("Lua", 2)]))).toEqual(["C#", "Other"]);
    expect(names(languageSlices([share("C#", 995), share("HLSL", 5)]))).toEqual(["C#", "HLSL"]);
  });

  it("keeps a language's colour whatever its rank", () => {
    const first = languageSlices([share("Rust", 9), share("TypeScript", 5)]);
    const second = languageSlices([share("TypeScript", 9), share("Rust", 5)]);
    expect(colors(first)).toEqual(["orange", "blue"]);
    expect(colors(second)).toEqual(["blue", "orange"]);
    expect(colors(languageSlices([share("Lua", 1)]))).toEqual(colors(languageSlices([share("Lua", 7)])));
  });

  it("gives a language the next free colour when a bigger one has its own", () => {
    expect(colors(languageSlices([share("C#", 9), share("Python", 5), share("C++", 3)]))).toEqual(["violet", "aqua", "yellow"]);
    const four = ["Lua", "Ruby", "Perl", "Zig"].map((n) => share(n, 1));
    expect(new Set(colors(languageSlices(four))).size).toBe(4);
  });

  it("has nothing to show without code", () => {
    expect(languageSlices([])).toEqual([]);
  });
});

describe("kindSlices", () => {
  it("keeps Other last, however big", () => {
    const slices = kindSlices([share("Other", 60), share("Textures", 30), share("Code", 10)]);
    expect(names(slices)).toEqual(["Textures", "Code", "Other"]);
    expect(colors(slices)).toEqual(["blue", "yellow", "rest"]);
    expect(slices.map((s) => s.percent)).toEqual([30, 10, 60]);
  });

  it("has no share to give when every file is empty", () => {
    expect(kindSlices([share("Other", 0)])[0].percent).toBe(0);
  });
});

describe("percentText", () => {
  it("rounds to a tenth and says when a share is smaller", () => {
    expect([71.25, 100, 0.1, 0.04, 0].map(percentText)).toEqual(["71.3 %", "100.0 %", "0.1 %", "<0.1 %", "0.0 %"]);
  });
});
