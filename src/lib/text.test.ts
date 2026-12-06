import { describe, expect, it } from "vitest";
import { formatBytes, middleTruncate, repoName } from "./text";

describe("formatBytes", () => {
  it("keeps three significant digits at most", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(12)).toBe("12 B");
    expect(formatBytes(999)).toBe("999 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(640 * 1024)).toBe("640 KB");
    expect(formatBytes(2_076_180)).toBe("2.0 MB");
    expect(formatBytes(300 * 1024 * 1024)).toBe("300 MB");
    expect(formatBytes(812 * 1024 * 1024)).toBe("812 MB");
    expect(formatBytes(1.3 * 1024 ** 3)).toBe("1.3 GB");
    expect(formatBytes(14.2 * 1024 * 1024)).toBe("14 MB");
    expect(formatBytes(1000 * 1024)).toBe("1.0 MB");
  });
});

describe("repoName", () => {
  it("is the last folder of either slash style", () => {
    expect(repoName("C:\\Projects\\gitgud")).toBe("gitgud");
    expect(repoName("/home/max/rover/")).toBe("rover");
    expect(repoName("solo")).toBe("solo");
  });
});

describe("middleTruncate", () => {
  it("leaves short text alone", () => {
    expect(middleTruncate("main", 10)).toBe("main");
    expect(middleTruncate("0123456789", 10)).toBe("0123456789");
  });

  it("keeps the start and more of the end", () => {
    const name = "feature/ocean-shader-refactor-for-urp-17-with-foam-falloff-v2-final";
    const short = middleTruncate(name, 40);
    expect(short).toHaveLength(40);
    expect(short).toBe("feature/ocean-sh…h-foam-falloff-v2-final");
  });
});
