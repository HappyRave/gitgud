import { Marked } from "marked";
import { join } from "node:path";
import process from "node:process";
import { readChangelog } from "../../../../scripts/release/changelogFiles.ts";
import { safeMarkdownRenderer } from "../../../../scripts/release/markdown.ts";
import { devBuilds, releaseNotes } from "$lib/notes";
import { fetchAll } from "$lib/release";

const markdown = new Marked({ renderer: safeMarkdownRenderer });

// The repo's notes files: main's, plus dev's `dev/` folder, which the Pages workflow brings over.
// The site builds from `site/` (its bundle doesn't keep source paths).
const CHANGELOG = join(process.cwd(), "..", "docs", "changelog");

export async function load({ fetch }) {
  const { releases, dev } = await fetchAll(fetch, process.env.GITHUB_TOKEN);
  const entries = readChangelog(CHANGELOG);
  const html = (md: string) => markdown.parse(md, { async: false });
  return {
    releases: releaseNotes(releases, entries).map((r) => ({ ...r, html: html(r.notes) })),
    dev: devBuilds(entries, dev, releases[0]?.tag ?? null).map((d) => ({ ...d, html: html(d.notes) })),
  };
}
