import { describe, expect, it } from "vitest";
import { preprocessCSS, resolveConfig } from "vite";
import { deviceLines, rewrite, rewriteBox, ROUNDED } from "./deviceLines";

const r = (v: string) => `round(nearest, ${v}, var(--dpx, 1px))`;

describe("rewriteBox", () => {
  it("rounds each literal px size of a box property", () => {
    expect(rewriteBox("height", "22px")).toBe(r("22px"));
    expect(rewriteBox("padding", "0 9px")).toBe(`0 ${r("9px")}`);
    expect(rewriteBox("margin", "-1px auto 2.5px")).toBe(`${r("-1px")} auto ${r("2.5px")}`);
    expect(rewriteBox("inset-block-start", "3px")).toBe(r("3px"));
  });

  it("rounds a calc() of px sizes whole", () => {
    expect(rewriteBox("width", "calc(12px + 2 * 3px)")).toBe(r("calc(12px + 2 * 3px)"));
  });

  it("leaves percentages, var(), keywords, zero and other properties alone", () => {
    expect(rewriteBox("width", "calc(100% - 8px)")).toBeNull();
    expect(rewriteBox("height", "var(--row-h, 24px)")).toBeNull();
    expect(rewriteBox("margin", "0 auto")).toBeNull();
    expect(rewriteBox("height", "0px")).toBeNull();
    expect(rewriteBox("font-size", "12px")).toBeNull();
    expect(rewriteBox("height", r("22px"))).toBeNull();
  });
});

describe("rewrite", () => {
  it("clears --lh after an all: reset, which leaves custom properties alone", () => {
    expect(rewrite("all", "unset")).toEqual([
      ["all", "unset"],
      ["--lh", "normal"],
    ]);
  });

  it("moves a font shorthand's line height into --lh and rounds it", () => {
    expect(rewrite("font", "600 10.5px/16px var(--mono)")).toEqual([
      ["font", "600 10.5px var(--mono)"],
      ["--lh", "16px"],
      ["line-height", ROUNDED],
    ]);
  });

  it("turns a plain ratio into em, so it follows each element's own font", () => {
    expect(rewrite("font", "12.5px/1.4 var(--body)")).toEqual([
      ["font", "12.5px var(--body)"],
      ["--lh", "1.4em"],
      ["line-height", ROUNDED],
    ]);
    expect(rewrite("line-height", "1.2")).toEqual([
      ["--lh", "1.2em"],
      ["line-height", ROUNDED],
    ]);
  });

  it("keeps a var() line height whole, commas included", () => {
    expect(rewrite("font", "10.5px/var(--row-h, 24px) var(--mono)")).toEqual([
      ["font", "10.5px var(--mono)"],
      ["--lh", "var(--row-h, 24px)"],
      ["line-height", ROUNDED],
    ]);
  });

  it("passes normal down from a shorthand without a line height", () => {
    expect(rewrite("font", "italic 11px var(--body)")).toEqual([
      ["font", "italic 11px var(--body)"],
      ["--lh", "normal"],
    ]);
    expect(rewrite("line-height", "normal")).toEqual([
      ["line-height", "normal"],
      ["--lh", "normal"],
    ]);
  });

  it("leaves keywords, system fonts and rounded values alone", () => {
    expect(rewrite("font", "inherit")).toBeNull();
    expect(rewrite("line-height", "inherit")).toBeNull();
    expect(rewrite("font", "menu")).toBeNull();
    expect(rewrite("line-height", ROUNDED)).toBeNull();
    expect(rewrite("font-size", "12px")).toBeNull();
  });
});

describe("deviceLines in vite's CSS pipeline", () => {
  it("rewrites every declaration once, in place", async () => {
    const config = await resolveConfig({ configFile: false, css: { postcss: { plugins: [deviceLines()] } } }, "serve");
    const { code } = await preprocessCSS(".a { color: red; font: 600 12px/18px x; height: 22px; } .b { font: 11px x; line-height: 1; }", "t.css", config);
    expect(code.replace(/\s+/g, " ").trim()).toBe(
      `.a { color: red; font: 600 12px x; --lh: 18px; line-height: ${ROUNDED}; height: ${r("22px")}; } .b { font: 11px x; --lh: normal; --lh: 1em; line-height: ${ROUNDED}; }`,
    );
  });
});
