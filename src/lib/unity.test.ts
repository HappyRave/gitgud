import { describe, expect, it } from "vitest";
import { isUnityYaml } from "./unity";

describe("isUnityYaml", () => {
  it("knows Unity's text asset extensions", () => {
    expect(isUnityYaml("Assets/Main.unity")).toBe(true);
    expect(isUnityYaml("Assets/Hero.PREFAB")).toBe(true);
    expect(isUnityYaml("Assets/hero.fbx")).toBe(false);
  });
});
