import { Marked } from "marked";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { versionConfig } from "./build.ts";
import { absoluteImages, frontMatter, imagePaths, parseAll, parseEntry, withFrontMatter } from "./changelog.ts";
import { draftItems, draftNotes, nightlySkips } from "./devBuild.ts";
import { safeMarkdownRenderer } from "./markdown.ts";
import { popupNotes, releaseBody } from "./notes.ts";
import { devChannelTakes, manifest, prunable } from "./publish.ts";
import { bumpVersion, notesProblems, VERSION_FILES } from "./release.ts";
import { compare, devVersion, isDev, newest, parse } from "./semver.ts";
import { args, ROOT } from "./sh.ts";

describe("arguments", () => {
  it("tells values, flags and the rest apart", () => {
    const { flags, values, rest } = args(["0.10.0", "--dry-run", "--channel", "dev", "--sha=abc", "--local", "extra"]);
    expect([...flags]).toEqual(["dry-run", "local"]);
    expect(Object.fromEntries(values)).toEqual({ channel: "dev", sha: "abc" });
    expect(rest).toEqual(["0.10.0", "extra"]);
  });

  it("doesn't take the next option for a value", () => {
    const { flags, values } = args(["--version", "--dry-run"]);
    expect([...flags]).toEqual(["version", "dry-run"]);
    expect(values.size).toBe(0);
  });
});

describe("versions", () => {
  it("parses releases and dev builds, and refuses anything else", () => {
    expect(parse("0.10.2")).toEqual({ major: 0, minor: 10, patch: 2, dev: null });
    expect(parse("0.10.2-dev.351")).toEqual({ major: 0, minor: 10, patch: 2, dev: 351 });
    for (const bad of ["1.2", "v1.2.3", "1.2.3-beta.1", "1.2.3-dev", "1.2.3-dev.x"]) {
      expect(() => parse(bad)).toThrow();
    }
  });

  it("orders a dev build below its release and dev builds by number", () => {
    const sorted = ["0.9.1", "0.10.0", "0.9.2-dev.12", "0.9.2-dev.9", "0.9.2", "0.10.0-dev.400"].sort(compare);
    expect(sorted).toEqual(["0.9.1", "0.9.2-dev.9", "0.9.2-dev.12", "0.9.2", "0.10.0-dev.400", "0.10.0"]);
    expect(newest(["0.9.1", "0.9.2-dev.3", "0.9.0"])).toBe("0.9.2-dev.3");
    expect(isDev("0.9.2-dev.3")).toBe(true);
  });

  it("puts a dev build after the newest release, before the next one", () => {
    expect(devVersion("0.9.1", ["0.9.0", "0.9.1"], 350)).toBe("0.9.2-dev.350");
    // A release being prepared: the version files hold it, untagged.
    expect(devVersion("0.10.0", ["0.9.1"], 360)).toBe("0.10.0-dev.360");
    // A hotfix released from main that dev hasn't merged yet.
    expect(devVersion("0.9.1", ["0.9.1", "0.9.2"], 370)).toBe("0.9.3-dev.370");
    expect(devVersion("0.1.0", [], 3)).toBe("0.1.0-dev.3");
    expect(() => devVersion("0.9.1-dev.3", [], 3)).toThrow();
    expect(() => devVersion("0.9.1", [], 0)).toThrow();
  });

  it("gives a dev build a version above every release it can be compared to", () => {
    for (const [file, tags] of [["0.9.1", ["0.9.1"]], ["0.10.0", ["0.9.1"]], ["0.9.1", ["0.9.1", "0.9.2"]]] as const) {
      const v = devVersion(file, tags, 99);
      for (const t of tags) {
        expect(compare(v, t)).toBeGreaterThan(0);
      }
    }
  });
});

const RELEASE = `---
date: 2026-12-20
---

# Ignored heading

Release and Dev channels: pick test builds in Settings.
Second line of the summary.

## Highlights

![Channels](media/0.10.0/channels.png)

- One
- Two
`;

describe("changelog files", () => {
  it("reads the date, the first plain paragraph and the list items", () => {
    const e = parseEntry("0.10.0", RELEASE);
    expect(e).toMatchObject({ version: "0.10.0", channel: "release", date: "2026-12-20", items: ["One", "Two"] });
    expect(e.summary).toBe("Release and Dev channels: pick test builds in Settings. Second line of the summary.");
    expect(e.body).toContain("https://raw.githubusercontent.com/HappyRave/gitgud/v0.10.0/docs/changelog/media/0.10.0/channels.png");
  });

  it("points dev notes' images at the dev branch, and leaves absolute ones alone", () => {
    expect(absoluteImages("![a](./media/x.png) ![b](https://x/y.png)", "dev")).toBe(
      "![a](https://raw.githubusercontent.com/HappyRave/gitgud/dev/docs/changelog/media/x.png) ![b](https://x/y.png)",
    );
    expect(imagePaths('![a](media/a.png) <img src="media/b.webp"> ![c](https://x/c.png)')).toEqual(["media/a.png", "media/b.webp"]);
  });

  it("sorts every file newest first and skips next.md", () => {
    const all = parseAll([
      ["0.9.1.md", "Old."],
      ["next.md", "Not yet."],
      ["dev/0.10.1-dev.5.md", "- a"],
      ["0.10.0.md", RELEASE],
      ["dev/0.10.0-dev.3.md", "- b"],
    ]);
    expect(all.map((e) => e.version)).toEqual(["0.10.1-dev.5", "0.10.0", "0.10.0-dev.3", "0.9.1"]);
    expect(all[0].channel).toBe("dev");
    expect(() => parseAll([["latest.md", "x"]])).toThrow();
  });

  it("writes front matter back the way it reads it", () => {
    const text = withFrontMatter({ date: "2026-12-14" }, "Body.\n");
    expect(frontMatter(text)).toEqual({ meta: { date: "2026-12-14" }, body: "Body." });
    expect(frontMatter("﻿No front matter\r\n")).toEqual({ meta: {}, body: "No front matter" });
  });
});

describe("notes", () => {
  it("gives the popup a release's summary, and a dev build's list cut at six", () => {
    expect(popupNotes(parseEntry("0.10.0", RELEASE))).toBe(parseEntry("0.10.0", RELEASE).summary);
    const dev = parseEntry("0.10.1-dev.5", ["- 1", "- 2", "- 3", "- 4", "- 5", "- 6", "- 7", "- 8"].join("\n"));
    expect(popupNotes(dev).split("\n")).toEqual(["- 1", "- 2", "- 3", "- 4", "- 5", "- 6", "- and 2 more"]);
  });

  it("builds the release body with downloads and how it was built", () => {
    const asset = { name: "gitgud_0.10.1-dev.5_x64-setup.exe", bytes: 1234567, sha256: "ab", about: "Installer" };
    const body = releaseBody(parseEntry("0.10.1-dev.5", "- Fix"), [asset], "locally");
    expect(body).toContain("# gitgud 0.10.1-dev.5 (dev build)");
    expect(body).toContain("| `gitgud_0.10.1-dev.5_x64-setup.exe` | 1,234,567 B | Installer | `ab` |");
    expect(body).toContain("Built locally");
    expect(releaseBody(parseEntry("0.10.0", RELEASE), [asset], "actions")).toContain("Built by GitHub Actions");
  });

  it("drafts dev notes from commit subjects, without release and merge commits", () => {
    const items = draftItems(["Fix the chip", "Dev build 0.9.2-dev.40", "Release v0.9.1", "Merge branch 'main' into dev", ""]);
    expect(items).toEqual(["Fix the chip"]);
    expect(draftNotes(items, "Try the chip")).toBe("Try the chip\n\n- Fix the chip\n");
  });
});

describe("nightly", () => {
  it("builds only the commit that was tested, and only with something new in it", () => {
    expect(nightlySkips("aaa", "aaa", ["Fix the chip"])).toBeNull();
    expect(nightlySkips("aaa", "aaa", [])).toMatch(/nothing new/);
    expect(nightlySkips("bbb", "aaa", ["Fix the chip"])).toMatch(/moved on to bbb while aaa/);
  });
});

describe("publishing", () => {
  it("writes the updater manifest the plugin reads", () => {
    const m = manifest(parseEntry("0.10.0", RELEASE), "SIG", new Date("2026-12-20T10:00:00.123Z"));
    expect(m).toEqual({
      version: "0.10.0",
      notes: parseEntry("0.10.0", RELEASE).summary,
      pub_date: "2026-12-20T10:00:00Z",
      platforms: {
        "windows-x86_64": {
          signature: "SIG",
          url: "https://github.com/HappyRave/gitgud/releases/download/v0.10.0/gitgud_0.10.0_x64-setup.exe",
        },
      },
    });
  });

  it("moves the dev channel only forward, to whichever of dev and release is newest", () => {
    expect(devChannelTakes(null, "0.9.2-dev.3")).toBe(true);
    expect(devChannelTakes("0.9.2-dev.3", "0.9.2-dev.4")).toBe(true);
    expect(devChannelTakes("0.9.2-dev.3", "0.9.2")).toBe(true);
    expect(devChannelTakes("0.10.0-dev.9", "0.9.2")).toBe(false);
  });

  it("prunes all but the newest dev releases", () => {
    expect(prunable(["0.9.2-dev.1", "0.9.2-dev.10", "0.9.2-dev.3", "0.10.0-dev.11"], 2)).toEqual(["0.9.2-dev.3", "0.9.2-dev.1"]);
  });
});

describe("releasing", () => {
  it("bumps only the package's own version line", () => {
    const toml = '[package]\nname = "x"\nversion = "0.9.1"\n\n[dependencies]\nfoo = { version = "0.9.1" }\n';
    expect(bumpVersion(toml, "0.9.1", "0.10.0")).toBe(toml.replace('version = "0.9.1"', 'version = "0.10.0"'));
    expect(bumpVersion('{\n  "version": "0.9.1"\n}', "0.9.1", "0.10.0")).toBe('{\n  "version": "0.10.0"\n}');
    expect(bumpVersion('{ "version": "0.9.0" }', "0.9.1", "0.10.0")).toBeNull();
  });

  it("bumps every crate of the workspace via [workspace.package]", () => {
    const rootToml = readFileSync(join(ROOT, "Cargo.toml"), "utf8");
    const members = /members = \[([^\]]*)\]/.exec(rootToml)![1];
    const crates = [...members.matchAll(/"([^"]+)"/g)].map((m) => `${m[1]}/Cargo.toml`);
    expect(crates).toContain("crates/gitgud-git/Cargo.toml");
    expect(VERSION_FILES.filter((f) => f.endsWith("Cargo.toml"))).toEqual(["Cargo.toml"]);
    for (const c of crates) {
      expect(readFileSync(join(ROOT, c), "utf8")).toMatch(/^version\.workspace\s*=\s*true/m);
    }
  });

  it("refuses notes without a summary or with a missing image", () => {
    expect(notesProblems(RELEASE.split("---")[2], () => true)).toEqual([]);
    expect(notesProblems("## Only a heading\n\n- item", () => true)).toEqual([
      "no summary paragraph (the first plain paragraph is the update popup's text)",
    ]);
    expect(notesProblems("Text.\n\n![x](media/x.png)", () => false)).toEqual(["missing image docs/changelog/media/x.png"]);
  });

  it("disables updater artifacts for unsigned PR builds", () => {
    expect(versionConfig("0.10.0", false)).toEqual({ version: "0.10.0" });
    expect(versionConfig("0.10.0", true)).toEqual({
      version: "0.10.0",
      bundle: { createUpdaterArtifacts: false },
    });
  });
});

describe("safe markdown", () => {
  it("escapes raw HTML and rejects unsafe link and image URLs", () => {
    const md = new Marked({ renderer: safeMarkdownRenderer });
    const out = md.parse(
      '<script>alert(1)</script>\n\nInline <img src=x onerror=alert(1)> [bad](javascript:alert(1)) [ctrl](java\tscript:alert(1)) [ok](https://example.com/a?b=1&c=2) [jump](#v1) ![pic](https://example.com/a.png) ![x](javascript:alert(1))',
      { async: false },
    );
    expect(out).not.toContain("<script>");
    expect(out).not.toContain("<img src=x");
    expect(out).not.toContain('href="javascript:');
    expect(out).not.toContain('src="javascript:');
    expect(out).toContain("&lt;script&gt;alert(1)&lt;/script&gt;");
    expect(out).toContain("&lt;img src=x onerror=alert(1)&gt;");
    expect(out).toContain('<a href="https://example.com/a?b=1&amp;c=2">ok</a>');
    expect(out).toContain('<a href="#v1">jump</a>');
    expect(out).toContain('<img src="https://example.com/a.png" alt="pic">');
  });
});
