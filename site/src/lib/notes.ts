import type { Entry } from "../../../scripts/release/changelog.ts";
import { compare } from "../../../scripts/release/semver.ts";
import { notes, type Release, summary } from "./release";

export type ShownRelease = Release & { summary: string; notes: string };
export type DevBuild = {
  version: string;
  date: string | null;
  notes: string;
  built: Entry["built"];
  installer: string | null;
  url: string | null;
};

/**
 * Releases as the Changelog shows them: notes from the repo's `docs/changelog/<version>.md` where
 * there is one, else from the GitHub release's body (versions from before the channels).
 */
export function releaseNotes(releases: readonly Release[], entries: readonly Entry[]): ShownRelease[] {
  const byVersion = new Map(entries.filter((e) => e.channel === "release").map((e) => [e.version, e]));
  return releases.map((r) => {
    const entry = byVersion.get(r.tag.replace(/^v/, ""));
    return entry ? { ...r, summary: entry.summary, notes: entry.body } : { ...r, summary: summary(r.body), notes: notes(r.body) };
  });
}

/** Dev builds newer than the newest release, newest first, with their download when it's still up. */
export function devBuilds(entries: readonly Entry[], prereleases: readonly Release[], latest: string | null): DevBuild[] {
  const byTag = new Map(prereleases.map((r) => [r.tag, r]));
  const newer = (v: string) => latest === null || compare(v, latest.replace(/^v/, "")) > 0;
  return entries
    .filter((e) => e.channel === "dev" && newer(e.version))
    .map((e) => {
      const gh = byTag.get(`v${e.version}`);
      return { version: e.version, date: e.date, notes: e.body, built: e.built, installer: gh?.installer ?? null, url: gh?.url ?? null };
    });
}
