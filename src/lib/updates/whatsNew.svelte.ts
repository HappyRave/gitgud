import notes from "virtual:changelog";
import type { Note } from "../../build/changelog.ts";
import { prefs, setLastRun, setNotesSeen } from "$lib/prefs.svelte";
import { APP_VERSION, BUILD_CHANNEL, compareVersions } from "./version";

export type { Note };

/** The What's new tab (R22 W1): there or not, the one shown or not, and the version it shows. */
export const whatsNew = $state({ open: false, shown: false, version: null as string | null });

/** The tab bar's view of it. */
export const whatsNewTab = () => (!whatsNew.open ? "closed" : whatsNew.shown ? "shown" : "open");

export const allNotes: readonly Note[] = notes;

export const noteFor = (version: string) => allNotes.find((n) => n.version === version) ?? null;

/** Releases, newest first. */
export const releaseNotes = (all: readonly Note[] = allNotes) => all.filter((n) => n.channel === "release");

/** Dev builds newer than the newest release up to `upTo`, newest first: "dev since 0.10.0". */
export function devSinceRelease(all: readonly Note[] = allNotes, upTo = APP_VERSION): Note[] {
  const release = releaseNotes(all)[0]?.version;
  return all.filter(
    (n) =>
      n.channel === "dev" &&
      (!release || compareVersions(n.version, release) > 0) &&
      compareVersions(n.version, upTo) <= 0,
  );
}

/** Dev builds that going back from this one to `release` takes away, newest first. */
export const lostGoingBack = (release: string, all: readonly Note[] = allNotes) =>
  all.filter(
    (n) => n.channel === "dev" && compareVersions(n.version, release) > 0 && compareVersions(n.version, APP_VERSION) <= 0,
  );

/** A dev build's chip carries a dot until its notes are opened (R22 M1). */
export const chipDot = () => BUILD_CHANNEL === "dev" && prefs.notesSeen !== APP_VERSION;

/** Opens (or shows) the tab at `version`; with none, this build's notes, else the newest. */
export function openWhatsNew(version: string | null = null) {
  whatsNew.version = version ?? (noteFor(APP_VERSION) ? APP_VERSION : (allNotes[0]?.version ?? null));
  whatsNew.open = true;
  whatsNew.shown = true;
  setNotesSeen(APP_VERSION);
}

/** Shows the tab again as it was left. */
export function showWhatsNew() {
  whatsNew.shown = whatsNew.open;
}

export function closeWhatsNew() {
  whatsNew.open = false;
  whatsNew.shown = false;
}

/**
 * Called once at startup: opens What's new by itself on the first run of a newer release (R22, Max:
 * "just the dot is okay" for dev updates). An install from before channels left no last-run mark,
 * so any other gitgud setting counts as having run before.
 */
export function onLaunch(storage: Storage = localStorage): boolean {
  const before =
    prefs.lastRun ?? (Object.keys(storage).some((k) => k.startsWith("gitgud.") && k !== "gitgud.lastRun") ? "" : null);
  setLastRun(APP_VERSION);
  const updated = before !== null && before !== APP_VERSION && (before === "" || compareVersions(APP_VERSION, before) > 0);
  if (updated && BUILD_CHANNEL === "release" && noteFor(APP_VERSION)) {
    openWhatsNew(APP_VERSION);
    return true;
  }
  return false;
}
