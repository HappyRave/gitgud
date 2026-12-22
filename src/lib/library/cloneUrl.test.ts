import { describe, expect, it } from "vitest";
import { cloneUrlFrom } from "./cloneUrl";

describe("cloneUrlFrom", () => {
  it("takes the URL out of a copied clone command", () => {
    expect(cloneUrlFrom("git clone https://me@bitbucket.org/team/3d-parts.git")).toBe(
      "https://me@bitbucket.org/team/3d-parts.git",
    );
    expect(cloneUrlFrom("  git clone git@github.com:org/repo.git  ")).toBe("git@github.com:org/repo.git");
  });

  it("skips flags, flag values and a target folder", () => {
    expect(cloneUrlFrom("git clone -b main --depth=1 https://x.org/a/b.git my-dir")).toBe("https://x.org/a/b.git");
    expect(cloneUrlFrom("git clone \"https://x.org/a/b.git\"")).toBe("https://x.org/a/b.git");
  });

  it("leaves a plain URL and an unfinished command alone", () => {
    expect(cloneUrlFrom("https://x.org/a/b.git")).toBe("https://x.org/a/b.git");
    expect(cloneUrlFrom("git clone ")).toBe("git clone ");
  });
});
