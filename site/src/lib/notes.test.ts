import { describe, expect, it } from "vitest";
import { parseEntry } from "../../../scripts/release/changelog.ts";
import { devBuilds, releaseNotes } from "./notes";
import type { Release } from "./release";

const release = (tag: string, body = `Summary of ${tag}.\n\n## Downloads\n\n| a |`): Release => ({
  tag,
  name: `gitgud ${tag}`,
  date: "2026-12-01T10:00:00Z",
  url: `https://github.com/HappyRave/gitgud/releases/tag/${tag}`,
  body,
  installer: `https://dl/${tag}/setup.exe`,
  portable: null,
});

describe("the Changelog's notes", () => {
  it("takes a release's notes from the repo's file, else from its GitHub body", () => {
    const shown = releaseNotes(
      [release("v0.10.0"), release("v0.9.1")],
      [parseEntry("0.10.0", "Channels for everyone.\n\n## Highlights\n\n![x](media/0.10.0/x.png)")],
    );
    expect(shown[0].summary).toBe("Channels for everyone.");
    expect(shown[0].notes).toContain("https://raw.githubusercontent.com/HappyRave/gitgud/v0.10.0/docs/changelog/media/0.10.0/x.png");
    expect(shown[1].summary).toBe("Summary of v0.9.1.");
    expect(shown[1].notes).not.toContain("Downloads");
  });

  it("lists the dev builds since the latest release, with downloads that are still up", () => {
    const entries = [
      parseEntry("0.10.1-dev.380", "---\ndate: 2026-12-22\nbuilt: locally\n---\n- New"),
      parseEntry("0.10.1-dev.371", "- Older"),
      parseEntry("0.10.0-dev.360", "- Before the release"),
      parseEntry("0.10.0", "Release."),
    ];
    const builds = devBuilds(entries, [release("v0.10.1-dev.380")], "v0.10.0");
    expect(builds.map((b) => b.version)).toEqual(["0.10.1-dev.380", "0.10.1-dev.371"]);
    expect(builds[0]).toMatchObject({ date: "2026-12-22", built: "locally", installer: "https://dl/v0.10.1-dev.380/setup.exe" });
    expect(builds[1]).toMatchObject({ installer: null, url: null });
  });
});
