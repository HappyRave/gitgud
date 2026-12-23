import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { builtFiles, NSIS, setupName } from "./build.ts";
import { type Entry, REPO } from "./changelog.ts";
import { readChangelog } from "./changelogFiles.ts";
import { type Asset, type BuiltBy, popupNotes, releaseBody } from "./notes.ts";
import { compare, isDev, parse } from "./semver.ts";
import { args, CHANGELOG, fail, out, tryOut } from "./sh.ts";

export const DEV_CHANNEL_TAG = "channel-dev";
export const RELEASE_MANIFEST = `https://github.com/${REPO}/releases/latest/download/latest.json`;
export const DEV_MANIFEST = `https://github.com/${REPO}/releases/download/${DEV_CHANNEL_TAG}/latest.json`;
export const KEEP_DEV_RELEASES = 20;

export interface Manifest {
  version: string;
  notes: string;
  pub_date: string;
  platforms: Record<string, { signature: string; url: string }>;
}

export function manifest(entry: Entry, signature: string, now: Date): Manifest {
  return {
    version: entry.version,
    notes: popupNotes(entry),
    pub_date: now.toISOString().replace(/\.\d{3}Z$/, "Z"),
    platforms: {
      "windows-x86_64": {
        signature,
        url: `https://github.com/${REPO}/releases/download/v${entry.version}/${setupName(entry.version)}`,
      },
    },
  };
}

/** Whether the dev channel's manifest should become `next`: it serves the newest of dev and release. */
export function devChannelTakes(current: string | null, next: string): boolean {
  return current === null || compare(next, current) > 0;
}

/** Dev release tags to delete: all but the newest `keep`. */
export function prunable(devVersions: readonly string[], keep: number): string[] {
  return [...devVersions].sort((a, b) => compare(b, a)).slice(keep);
}

function sha256(path: string): string {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

function assets(version: string): Asset[] {
  const f = builtFiles(version);
  const about: [string, string][] = [
    [f.setup, "Per-user installer (`gitgud` + `gitgud-cli` on user `PATH` + bundled MinGit & git-lfs fallback). **Updates itself.**"],
    [f.zip, "Portable folder with bundled MinGit & git-lfs; extract and run. Tells you about updates and links here."],
    [f.exe, "Standalone executable (needs system Git `>= 2.45.2` on `PATH`)"],
  ];
  return about.map(([path, text]) => ({ name: basename(path), bytes: statSync(path).size, sha256: sha256(path), about: text }));
}

function entryFor(version: string): Entry {
  const entry = readChangelog(CHANGELOG).find((e) => e.version === version);
  if (!entry) {
    fail(`no notes for ${version}: docs/changelog/${isDev(version) ? "dev/" : ""}${version}.md is missing`);
  }
  if (!entry.summary && entry.items.length === 0) {
    fail(`the notes for ${version} are empty`);
  }
  return entry;
}

async function servedVersion(url: string): Promise<string | null> {
  const res = await fetch(url, { redirect: "follow", headers: { "cache-control": "no-cache" } });
  if (res.status === 404) {
    return null;
  }
  if (!res.ok) {
    throw new Error(`${url}: HTTP ${res.status}`);
  }
  return String(((await res.json()) as Manifest).version);
}

async function waitFor(url: string, want: (v: string | null) => boolean, what: string) {
  let seen: string | null = null;
  for (let i = 0; i < 8; i++) {
    if (i > 0) {
      await new Promise((r) => setTimeout(r, 10_000));
    }
    try {
      seen = await servedVersion(url);
      if (want(seen)) {
        return;
      }
    } catch (e) {
      console.log(`not ready: ${(e as Error).message}`);
    }
  }
  fail(`${what}: ${url} serves '${seen}'`);
}

function devChannelVersion(): string | null {
  const dir = mkdtempSync(join(tmpdir(), "gitgud-channel-"));
  try {
    if (tryOut("gh", ["release", "download", DEV_CHANNEL_TAG, "-R", REPO, "-p", "latest.json", "-D", dir]) === null) {
      return null;
    }
    return String(JSON.parse(readFileSync(join(dir, "latest.json"), "utf8")).version);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function updateDevChannel(manifestPath: string, version: string, sha: string) {
  if (tryOut("gh", ["release", "view", DEV_CHANNEL_TAG, "-R", REPO, "--json", "tagName"]) === null) {
    out("gh", [
      "release", "create", DEV_CHANNEL_TAG, "-R", REPO, "--target", sha, "--prerelease", "--latest=false",
      "--title", "Dev channel", "--notes", "Holds the Dev channel's update manifest. The builds themselves are the `v*-dev.*` prereleases.",
    ]);
  }
  const current = devChannelVersion();
  if (!devChannelTakes(current, version)) {
    console.log(`Dev channel stays on ${current} (newer than ${version}).`);
    return false;
  }
  out("gh", ["release", "upload", DEV_CHANNEL_TAG, "-R", REPO, "--clobber", manifestPath]);
  console.log(`Dev channel now serves ${version}.`);
  return true;
}

function pruneDevReleases() {
  const tags = out("gh", ["release", "list", "-R", REPO, "--limit", "300", "--json", "tagName", "--jq", ".[].tagName"])
    .split("\n")
    .map((t) => t.trim())
    .filter((t) => /^v\d+\.\d+\.\d+-dev\.\d+$/.test(t))
    .map((t) => t.slice(1));
  for (const v of prunable(tags, KEEP_DEV_RELEASES)) {
    out("gh", ["release", "delete", `v${v}`, "-R", REPO, "--cleanup-tag", "--yes"]);
    console.log(`Pruned dev release v${v}.`);
  }
}

/** Publishes the build of `version` made from commit `sha`; for a version already out, only finishes moving the channels. */
export async function publish(version: string, sha: string, builtBy: BuiltBy) {
  parse(version);
  const dev = isDev(version);
  const tag = `v${version}`;
  const manifestPath = join(NSIS, "latest.json");
  if (tryOut("gh", ["release", "view", tag, "-R", REPO, "--json", "tagName"]) !== null) {
    // Its own manifest: a rebuild's signature doesn't match the installer that is out.
    out("gh", ["release", "download", tag, "-R", REPO, "-p", "latest.json", "-O", manifestPath, "--clobber"]);
    console.log(`${tag} is already published; checking the channels.`);
  } else {
    const entry = entryFor(version);
    const files = builtFiles(version);
    const m = manifest(entry, readFileSync(files.sig, "utf8").trim(), new Date());
    writeFileSync(manifestPath, JSON.stringify(m, null, 2));
    const bodyPath = join(NSIS, "release-notes.md");
    writeFileSync(bodyPath, releaseBody(entry, assets(version), builtBy));
    out("gh", [
      "release", "create", tag, "-R", REPO, "--target", sha, "--title", dev ? `gitgud ${version} (dev)` : `gitgud ${version}`,
      "--notes-file", bodyPath, ...(dev ? ["--prerelease", "--latest=false"] : ["--latest"]),
      files.setup, files.sig, files.zip, files.exe, manifestPath,
    ]);
    console.log(`Published ${tag}.`);
  }

  const devTook = updateDevChannel(manifestPath, version, sha);
  if (dev) {
    await waitFor(RELEASE_MANIFEST, (v) => v !== null && !isDev(v), "the release channel must never serve a dev build");
    pruneDevReleases();
  } else {
    await waitFor(RELEASE_MANIFEST, (v) => v === version, "the release channel didn't move to this release");
  }
  if (devTook) {
    await waitFor(DEV_MANIFEST, (v) => v === version, "the dev channel didn't move to this build");
  }
  console.log(`Done: https://github.com/${REPO}/releases/tag/${tag}`);
}

if (resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  const { values } = args();
  const usage = "usage: node scripts/release/publish.ts --version <v> --sha <commit> --built-by actions|locally";
  const version = values.get("version") ?? fail(usage);
  const sha = values.get("sha") ?? fail(usage);
  const builtBy = values.get("built-by");
  if (builtBy !== "actions" && builtBy !== "locally") {
    fail(usage);
  }
  await publish(version, sha, builtBy);
}
