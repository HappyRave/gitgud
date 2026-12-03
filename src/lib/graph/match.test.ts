import { describe, expect, it } from "vitest";
import { pathParts, splitMatch } from "./match";

describe("pathParts", () => {
  it("splits folder, name and a match spanning both", () => {
    expect(pathParts("Assets/Sys.cs", "ts/sy")).toEqual([
      { text: "Asse", dir: true, mark: false },
      { text: "ts/", dir: true, mark: true },
      { text: "Sy", dir: false, mark: true },
      { text: "s.cs", dir: false, mark: false },
    ]);
  });

  it("keeps folder and name apart with no query", () => {
    expect(pathParts("a/b.cs", null)).toEqual([
      { text: "a/", dir: true, mark: false },
      { text: "b.cs", dir: false, mark: false },
    ]);
  });
});

describe("splitMatch", () => {
  it("cuts around the first match, keeping the text's case", () => {
    expect(splitMatch("Init towards SystemStaticSettings", " systemsta ")).toEqual({
      before: "Init towards ",
      mark: "SystemSta",
      after: "ticSettings",
    });
  });

  it("marks nothing when the query isn't in the text or is blank", () => {
    expect(splitMatch("Fix boot order", "settings")).toEqual({ before: "Fix boot order", mark: "", after: "" });
    expect(splitMatch("Fix boot order", "  ")).toEqual({ before: "Fix boot order", mark: "", after: "" });
  });
});
