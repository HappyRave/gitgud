import { describe, expect, it } from "vitest";
import { extCounts, extOf, isEmptyQuery, markRuns, matchesFilter, parseFilter, type FileFacts } from "./filter";

const facts = (f: Partial<FileFacts> = {}) => () => ({ isNew: false, isDeleted: false, isModified: true, isLfs: false, eolOnly: false, ...f });
const passes = (path: string, text: string, exts: string[] = [], f?: Partial<FileFacts>) =>
  matchesFilter(path, parseFilter(text), new Set(exts), facts(f));

describe("the working-copy filter", () => {
  it("matches plain words anywhere in the path, case-insensitive, all of them", () => {
    expect(passes("Assets/Tests/EditMode/EngineTests.cs", "test")).toBe(true);
    expect(passes("Assets/Art/Buoy.FBX", "fbx")).toBe(true);
    expect(passes("Assets/Art/Buoy.fbx", "buoy art")).toBe(true);
    expect(passes("Assets/Art/Buoy.fbx", "buoy scripts")).toBe(false);
  });

  it("treats * and ? as a pattern over the whole path or the file name", () => {
    expect(passes("Assets/Prefabs/Buoy_A.prefab", "*.prefab")).toBe(true);
    expect(passes("Assets/Prefabs/Buoy_A.prefab.meta", "*.prefab")).toBe(false);
    expect(passes("Assets/Prefabs/Buoy_A.prefab", "buoy_?.prefab")).toBe(true);
    expect(passes("Assets/Prefabs/Buoy_A.prefab", "assets/*/buoy*")).toBe(true);
  });

  it("narrows by ext:, dir: and is: words", () => {
    expect(passes("Assets/Art/Buoy.fbx", "ext:fbx")).toBe(true);
    expect(passes("Assets/Art/Buoy.fbx", "ext:.png")).toBe(false);
    expect(passes("Assets/Tests/A.cs", "dir:assets/tests")).toBe(true);
    expect(passes("Assets/Tests/A.cs", "dir:Tests/")).toBe(true);
    expect(passes("Assets/Testsuite/A.cs", "dir:tests")).toBe(false);
    expect(passes("a.cs", "is:new", [], { isNew: true, isModified: false })).toBe(true);
    expect(passes("a.cs", "is:new")).toBe(false);
    expect(passes("a.shader", "is:eol", [], { eolOnly: true })).toBe(true);
    expect(passes("a.psd", "is:lfs is:mod", [], { isLfs: true })).toBe(true);
  });

  it("keeps only the picked type chips, adding them up", () => {
    expect(passes("a.fbx", "", ["fbx", "png"])).toBe(true);
    expect(passes("a.png", "", ["fbx", "png"])).toBe(true);
    expect(passes("a.cs", "", ["fbx", "png"])).toBe(false);
  });

  it("reads an empty field as no query and ignores empty words", () => {
    expect(isEmptyQuery(parseFilter("   "))).toBe(true);
    expect(isEmptyQuery(parseFilter("ext:"))).toBe(true);
    expect(passes("anything", "")).toBe(true);
  });

  it("names file types by the text after the last dot", () => {
    expect(extOf("Assets/Buoy.prefab.meta")).toBe("meta");
    expect(extOf("Assets/Engine.CS")).toBe("cs");
    expect(extOf("Makefile")).toBe("");
    expect(extOf(".gitignore")).toBe("");
    expect(extCounts(["a.cs", "b.cs", "c.fbx", "d.png", "e.png"])).toEqual([["cs", 2], ["png", 2], ["fbx", 1]]);
  });

  it("cuts text into plain and matching runs for the marks", () => {
    expect(markRuns("EngineTests.cs", ["test"])).toEqual([
      { text: "Engine", hit: false },
      { text: "Test", hit: true },
      { text: "s.cs", hit: false },
    ]);
    expect(markRuns("a.cs", [])).toEqual([{ text: "a.cs", hit: false }]);
  });
});
