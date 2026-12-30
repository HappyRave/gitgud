import { type ChannelHeads, type UpdateInfo, updateChannels, updateCheck } from "$lib/api";
import { prefs, setSkippedUpdate, setUpdateChannel, type UpdateEvery } from "$lib/prefs.svelte";
import { APP_VERSION, type Channel, compareVersions } from "./version";

const HOUR_MS = 3_600_000;
const PERIOD_MS: Record<UpdateEvery, number | null> = {
  never: null,
  startup: null,
  "6h": 6 * HOUR_MS,
  "1h": HOUR_MS,
  "15m": HOUR_MS / 4,
};

/** Quiet checks every `every` (none for "never" / "startup"); returns the stop. */
export function scheduleUpdateChecks(every: UpdateEvery): () => void {
  const period = PERIOD_MS[every];
  if (period === null) {
    return () => {};
  }
  const timer = setInterval(() => void checkForUpdates(false), period);
  return () => clearInterval(timer);
}

/** The update being offered in the popup, and the state of the last check. */
export const updates = $state({
  offer: null as UpdateInfo | null,
  checking: false,
  /** Outcome of the last manual check, for Settings: "up to date" or the error. */
  result: null as string | null,
  /** When the last check answered, ms since the epoch. */
  checkedAt: null as number | null,
  /** What each channel serves, for Settings › Updates' cards; null until asked. */
  heads: null as ChannelHeads | null,
  headsError: null as string | null,
});

let checkSeq = 0;
let headsSeq = 0;

/**
 * Looks for a newer build on the chosen channel and offers it. The startup check (`manual` false)
 * skips the version the user skipped and only logs its errors; a manual one always offers and reports,
 * in place of a check still running.
 */
export async function checkForUpdates(manual: boolean) {
  // The backend installs what it last found: a timed check must not change it under an offer.
  if (!manual && (updates.checking || updates.offer)) {
    return;
  }
  const mine = ++checkSeq;
  updates.checking = true;
  if (manual) {
    updates.result = null;
  }
  try {
    const found = await updateCheck(manual, prefs.updateChannel);
    if (mine !== checkSeq) {
      return;
    }
    updates.checkedAt = Date.now();
    if (!found) {
      if (manual) {
        updates.result = "gitgud is up to date.";
      }
      return;
    }
    if (manual || prefs.skippedUpdate !== found.version) {
      updates.offer = found;
    }
  } catch (e) {
    if (mine !== checkSeq) {
      return;
    }
    if (manual) {
      updates.result = String(e);
    } else {
      console.error("gitgud: update check failed:", e);
    }
  } finally {
    if (mine === checkSeq) {
      updates.checking = false;
    }
  }
}

/** Fills the channel cards. */
export async function loadChannelHeads() {
  const mine = ++headsSeq;
  updates.headsError = null;
  try {
    const heads = await updateChannels(true);
    if (mine === headsSeq) {
      updates.heads = heads;
    }
  } catch (e) {
    if (mine === headsSeq) {
      updates.headsError = String(e);
    }
  }
}

/**
 * Where this build stands against the release channel once Release is chosen (R22 S3): ahead (a dev
 * build newer than the release, kept until a release passes it), behind (the release is newer), or
 * level.
 */
export function standing(releaseVersion: string | null): "ahead" | "behind" | "level" | null {
  if (!releaseVersion) {
    return null;
  }
  const c = compareVersions(APP_VERSION, releaseVersion);
  return c > 0 ? "ahead" : c < 0 ? "behind" : "level";
}

/** Switches channel at once (nothing can break: this build stays) and checks the new one. */
export async function chooseChannel(channel: Channel) {
  if (prefs.updateChannel === channel) {
    return;
  }
  setUpdateChannel(channel);
  updates.result = null;
  await checkForUpdates(true);
}

/** Asks the release channel for the older release to go back to; the popup then confirms it. */
export async function offerGoingBack() {
  const mine = ++checkSeq;
  updates.checking = true;
  updates.result = null;
  try {
    const found = await updateCheck(true, "release", true);
    if (mine !== checkSeq) {
      return;
    }
    if (found) {
      updates.offer = found;
    } else {
      updates.result = "There is no older release to go back to.";
    }
  } catch (e) {
    if (mine === checkSeq) {
      updates.result = String(e);
    }
  } finally {
    if (mine === checkSeq) {
      updates.checking = false;
    }
  }
}

export function skipOffer() {
  if (updates.offer) {
    setSkippedUpdate(updates.offer.version);
  }
  updates.offer = null;
}

export function dismissOffer() {
  updates.offer = null;
}
