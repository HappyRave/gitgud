import { beforeEach, describe, expect, it } from "vitest";
import type { Note } from "../../build/changelog.ts";
import { prefs } from "$lib/prefs.svelte";
import { APP_VERSION } from "./version";
import {
  allNotes,
  chipDot,
  closeWhatsNew,
  devSinceRelease,
  onLaunch,
  openWhatsNew,
  releaseNotes,
  showWhatsNew,
  whatsNew,
  whatsNewTab,
} from "./whatsNew.svelte";

const note = (version: string, over: Partial<Note> = {}): Note => ({
  version,
  channel: version.includes("-dev.") ? "dev" : "release",
  date: "2026-12-14",
  summary: `About ${version}`,
  items: [],
  built: null,
  html: `<p>${version}</p>`,
  ...over,
});

const NOTES = [note("0.10.1-dev.380"), note("0.10.1-dev.371"), note("0.10.0"), note("0.10.0-dev.360"), note("0.9.1")];

beforeEach(() => {
  localStorage.clear();
  prefs.lastRun = null;
  prefs.notesSeen = null;
  closeWhatsNew();
});

describe("What's new", () => {
  it("lists releases, and the dev builds since the newest release up to this one", () => {
    expect(releaseNotes(NOTES).map((n) => n.version)).toEqual(["0.10.0", "0.9.1"]);
    expect(devSinceRelease(NOTES, "0.10.1-dev.371").map((n) => n.version)).toEqual(["0.10.1-dev.371"]);
    expect(devSinceRelease(NOTES, "0.10.1-dev.999").map((n) => n.version)).toEqual(["0.10.1-dev.380", "0.10.1-dev.371"]);
  });

  it("opens as a tab that other tabs hide and Ctrl+W closes, and remembers the notes were seen", () => {
    expect(whatsNewTab()).toBe("closed");
    openWhatsNew("0.9.1");
    expect(whatsNewTab()).toBe("shown");
    expect(whatsNew.version).toBe("0.9.1");
    expect(prefs.notesSeen).toBe(APP_VERSION);
    whatsNew.shown = false;
    expect(whatsNewTab()).toBe("open");
    showWhatsNew();
    expect(whatsNewTab()).toBe("shown");
    closeWhatsNew();
    expect(whatsNewTab()).toBe("closed");
  });

  it("puts no dot on a release build's chip", () => {
    expect(chipDot()).toBe(false);
  });

  it("stays shut on a fresh install and on a plain restart", () => {
    expect(onLaunch()).toBe(false);
    expect(prefs.lastRun).toBe(APP_VERSION);
    expect(onLaunch()).toBe(false);
    expect(whatsNew.open).toBe(false);
  });

  it("opens by itself after an update to a release that has notes, also from before channels existed", () => {
    const hasNotes = allNotes.some((n) => n.version === APP_VERSION);
    prefs.lastRun = "0.0.1";
    expect(onLaunch()).toBe(hasNotes);
    closeWhatsNew();

    prefs.lastRun = null;
    localStorage.clear();
    localStorage.setItem("gitgud.update.every", "6h");
    expect(onLaunch()).toBe(hasNotes);
  });

  it("stays shut after going back to an older release", () => {
    prefs.lastRun = "99.0.0-dev.1";
    expect(onLaunch()).toBe(false);
  });
});
