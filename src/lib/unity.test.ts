import { describe, expect, it } from "vitest";
import { isUnityYaml, lfsMatcher } from "./unity";

describe("lfsMatcher", () => {
  it("matches extensions anywhere, case-insensitively", () => {
    const lfs = lfsMatcher(["*.psd"]);
    expect(lfs("Art/Hero.PSD")).toBe(true);
    expect(lfs("Art/Hero.png")).toBe(false);
  });

  it("matches folder globs against the whole path, and bare names against the file name", () => {
    const lfs = lfsMatcher(["Assets/Art/*", "big?.bin"]);
    expect(lfs("Assets/Art/hero.fbx")).toBe(true);
    expect(lfs("Assets/Art/deep/hero.fbx")).toBe(false);
    expect(lfs("Other/Art/hero.fbx")).toBe(false);
    expect(lfs("data/big1.bin")).toBe(true);
    expect(lfs("Assets\\Art\\hero.fbx")).toBe(true);
  });

  it("matches nothing without patterns, and skips blank ones", () => {
    expect(lfsMatcher([])("a.psd")).toBe(false);
    expect(lfsMatcher(["  "])("a.psd")).toBe(false);
  });
});

describe("isUnityYaml", () => {
  it("knows Unity's text asset extensions", () => {
    expect(isUnityYaml("Assets/Main.unity")).toBe(true);
    expect(isUnityYaml("Assets/Hero.PREFAB")).toBe(true);
    expect(isUnityYaml("Assets/hero.fbx")).toBe(false);
  });
});
