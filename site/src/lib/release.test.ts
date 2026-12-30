import { describe, expect, it, vi } from "vitest";
import { fetchAll, formatDate, notes, parseReleases, readReleases, summary } from "./release";

const gh = (tag: string, date: string | null, extra: Record<string, unknown> = {}) => ({
  tag_name: tag,
  name: `gitgud ${tag}`,
  published_at: date,
  html_url: `https://github.com/HappyRave/gitgud/releases/tag/${tag}`,
  body: `Summary of ${tag}.\n\n- a change`,
  draft: false,
  prerelease: false,
  assets: [
    { name: `gitgud_${tag.slice(1)}_x64-setup.exe`, browser_download_url: `https://dl/${tag}/setup.exe` },
    { name: `gitgud_${tag.slice(1)}_x64-setup.exe.sig`, browser_download_url: `https://dl/${tag}/setup.exe.sig` },
    { name: `gitgud_${tag.slice(1)}_x64-portable.zip`, browser_download_url: `https://dl/${tag}/portable.zip` },
    { name: "latest.json", browser_download_url: `https://dl/${tag}/latest.json` },
  ],
  ...extra,
});

describe("parseReleases", () => {
  it("keeps published releases, newest first, with their installer and portable zip", () => {
    const releases = parseReleases([gh("v0.6.0", "2026-11-20T10:00:00Z"), gh("v0.7.1", "2026-12-05T10:00:00Z"), gh("v0.7.0", "2026-12-01T10:00:00Z")]);
    expect(releases.map((r) => r.tag)).toEqual(["v0.7.1", "v0.7.0", "v0.6.0"]);
    expect(releases[0].installer).toBe("https://dl/v0.7.1/setup.exe");
    expect(releases[0].portable).toBe("https://dl/v0.7.1/portable.zip");
  });

  it("leaves out drafts, pre-releases and unpublished ones", () => {
    const releases = parseReleases([
      gh("v0.8.0", null, { draft: true }),
      gh("v0.7.2", "2026-12-06T10:00:00Z", { prerelease: true }),
      gh("v0.7.1", "2026-12-05T10:00:00Z"),
    ]);
    expect(releases.map((r) => r.tag)).toEqual(["v0.7.1"]);
    expect(parseReleases([gh("v0.7.2-dev.9", "2026-12-06T10:00:00Z", { prerelease: true })], true).map((r) => r.tag)).toEqual([
      "v0.7.2-dev.9",
    ]);
  });

  it("falls back to the tag when a release has no name, and to null when an asset is missing", () => {
    const [r] = parseReleases([gh("v0.1.0", "2026-11-21T10:00:00Z", { name: " ", assets: [] })]);
    expect(r.name).toBe("v0.1.0");
    expect(r.installer).toBeNull();
    expect(r.portable).toBeNull();
  });

  it("refuses something that isn't a list", () => {
    expect(() => parseReleases({ message: "Not Found" })).toThrow(/expected a list/);
  });
});

describe("summary", () => {
  it("is the first paragraph on one line", () => {
    expect(summary("Faster pulls,\nfewer stalls.\r\n\r\n- one\n- two")).toBe("Faster pulls, fewer stalls.");
    expect(summary("")).toBe("");
  });

  it("skips headings, tables and lists, and drops emphasis", () => {
    expect(summary("# gitgud v0.7.1\n\n| a | b |\n\nFaster **gitgud** with `git`.\n\n- one")).toBe("Faster gitgud with git.");
    expect(summary("# only a title")).toBe("");
  });
});

describe("notes", () => {
  it("drops the title and the Downloads and Verification sections", () => {
    const body = "# gitgud v1\n\nSummary.\n\n## Downloads (Windows x64)\n\n| x |\n\n## What's New\n\n- a\n\n## Verification\n\n- tests\n\n## Caveats\n\n- unsigned";
    expect(notes(body)).toBe("Summary.\n\n## What's New\n\n- a\n\n## Caveats\n\n- unsigned");
  });
});

describe("formatDate", () => {
  it("is day, short month, year, in UTC", () => {
    expect(formatDate("2026-12-05T23:30:00Z")).toBe("5 Dec 2026");
  });
});

describe("fetchAll", () => {
  it("reads the releases once for every load, and again after a failure", async () => {
    const answer = () => vi.fn(async () => new Response(JSON.stringify([gh("v0.7.1", "2026-12-05T10:00:00Z")])));
    const down = async () => new Response("rate limited", { status: 403 });
    await expect(fetchAll(down as unknown as typeof fetch)).rejects.toThrow(/HTTP 403/);

    const [layout, page] = [answer(), answer()];
    const both = await Promise.all([fetchAll(layout as unknown as typeof fetch), fetchAll(page as unknown as typeof fetch)]);
    expect(both.map((r) => r.releases[0].tag)).toEqual(["v0.7.1", "v0.7.1"]);
    expect([layout.mock.calls.length, page.mock.calls.length]).toEqual([1, 0]);
  });
});

describe("readReleases", () => {
  it("asks the GitHub API, with the token when there is one", async () => {
    const fetcher = vi.fn(async () => new Response(JSON.stringify([gh("v0.7.1", "2026-12-05T10:00:00Z")])));
    const { releases } = await readReleases(fetcher as unknown as typeof fetch, "t0k");
    expect(releases[0].tag).toBe("v0.7.1");
    const [url, init] = fetcher.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("https://api.github.com/repos/HappyRave/gitgud/releases?per_page=100&page=1");
    expect((init.headers as Record<string, string>).authorization).toBe("Bearer t0k");
  });

  it("fails loud on an HTTP error or no release", async () => {
    const down = async () => new Response("rate limited", { status: 403 });
    await expect(readReleases(down as unknown as typeof fetch)).rejects.toThrow(/HTTP 403 rate limited/);
    const empty = async () => new Response("[]");
    await expect(readReleases(empty as unknown as typeof fetch)).rejects.toThrow(/no published release/);
  });
});
