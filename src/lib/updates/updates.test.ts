import { beforeEach, describe, expect, it, vi } from "vitest";
import type { UpdateInfo } from "$lib/api";
import { prefs } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import { checkForUpdates, chooseChannel, dismissOffer, offerGoingBack, scheduleUpdateChecks, skipOffer, updates } from "./updates.svelte";

const OFFER: UpdateInfo = {
  version: "0.2.0",
  current: "0.1.3",
  notes: "New things.",
  portable: false,
  page: "https://github.com/HappyRave/gitgud/releases/tag/v0.2.0",
  channel: "release",
  older: false,
};

beforeEach(() => {
  localStorage.clear();
  prefs.skippedUpdate = null;
  updates.offer = null;
  updates.result = null;
});

describe("update checks", () => {
  it("offers a newer release at startup", async () => {
    const calls = mockCommands({ update_check: () => OFFER });
    await checkForUpdates(false);
    expect(updates.offer).toEqual(OFFER);
    expect(calls[0].args).toEqual({ manual: false, channel: "release", older: false });
  });

  it("stays quiet at startup about a skipped version, but a manual check still offers it", async () => {
    mockCommands({ update_check: () => OFFER });
    await checkForUpdates(false);
    skipOffer();
    expect(updates.offer).toBeNull();
    expect(localStorage.getItem("gitgud.update.skipped")).toBe("0.2.0");

    await checkForUpdates(false);
    expect(updates.offer).toBeNull();

    await checkForUpdates(true);
    expect(updates.offer).toEqual(OFFER);
  });

  it("offers a release newer than the skipped one", async () => {
    prefs.skippedUpdate = "0.1.9";
    mockCommands({ update_check: () => OFFER });
    await checkForUpdates(false);
    expect(updates.offer).toEqual(OFFER);
  });

  it("Later closes the popup without skipping", async () => {
    mockCommands({ update_check: () => OFFER });
    await checkForUpdates(false);
    dismissOffer();
    expect(updates.offer).toBeNull();
    await checkForUpdates(false);
    expect(updates.offer).toEqual(OFFER);
  });

  it("a manual check reports up to date or the error", async () => {
    mockCommands({ update_check: () => null });
    await checkForUpdates(true);
    expect(updates.result).toBe("gitgud is up to date.");

    mockCommands({
      update_check: () => {
        throw "cannot check for updates: offline";
      },
    });
    await checkForUpdates(true);
    expect(updates.result).toBe("cannot check for updates: offline");
    expect(updates.checking).toBe(false);
  });

  it("checks again on the chosen interval, and not for never / startup", async () => {
    vi.useFakeTimers();
    try {
      const calls = mockCommands({ update_check: () => null });
      const stopNever = scheduleUpdateChecks("never");
      const stopStartup = scheduleUpdateChecks("startup");
      await vi.advanceTimersByTimeAsync(24 * 3_600_000);
      expect(calls).toHaveLength(0);
      stopNever();
      stopStartup();

      const stop = scheduleUpdateChecks("15m");
      await vi.advanceTimersByTimeAsync(15 * 60_000 - 1);
      expect(calls).toHaveLength(0);
      await vi.advanceTimersByTimeAsync(1);
      expect(calls).toHaveLength(1);
      expect(calls[0].args).toEqual({ manual: false, channel: "release", older: false });
      await vi.advanceTimersByTimeAsync(45 * 60_000);
      expect(calls).toHaveLength(4);
      stop();
      await vi.advanceTimersByTimeAsync(3_600_000);
      expect(calls).toHaveLength(4);
    } finally {
      vi.useRealTimers();
    }
  });

  it("a timed check leaves an offer still on screen alone, as Install takes what was last found", async () => {
    const calls = mockCommands({ update_check: () => OFFER });
    await checkForUpdates(false);
    await checkForUpdates(false);
    expect(calls).toHaveLength(1);
    await checkForUpdates(true);
    expect(calls).toHaveLength(2);
  });

  describe("asked for while another check runs", () => {
    const DEV: UpdateInfo = { ...OFFER, version: "0.3.0-dev.4", channel: "dev" };
    const OLDER: UpdateInfo = { ...OFFER, version: "0.1.0", older: true };

    /** Every check waits; `answer(i, …)` settles the i-th one. */
    function held() {
      const answers: ((found: UpdateInfo | null) => void)[] = [];
      const calls = mockCommands({ update_check: () => new Promise<UpdateInfo | null>((resolve) => answers.push(resolve)) });
      const answer = async (i: number, found: UpdateInfo | null) => {
        await vi.waitFor(() => expect(answers.length).toBeGreaterThan(i));
        answers[i](found);
      };
      return { calls, answer };
    }

    it("choosing a channel checks it at once, and the older answer is dropped", async () => {
      const { calls, answer } = held();
      const quiet = checkForUpdates(false);
      const chosen = chooseChannel("dev");
      await answer(1, DEV);
      await chosen;
      expect(calls.map((c) => c.args)).toMatchObject([{ manual: false, channel: "release" }, { manual: true, channel: "dev" }]);
      expect(updates.offer).toEqual(DEV);
      expect(updates.checking).toBe(false);

      await answer(0, OFFER);
      await quiet;
      expect(updates.offer).toEqual(DEV);
    });

    it("going back offers the older release, not what a running check finds", async () => {
      const { answer } = held();
      const quiet = checkForUpdates(false);
      const back = offerGoingBack();
      await answer(0, OFFER);
      await quiet;
      expect(updates.offer).toBeNull();
      expect(updates.checking).toBe(true);
      await answer(1, OLDER);
      await back;
      expect(updates.offer).toEqual(OLDER);
      expect(updates.checking).toBe(false);
    });

    it("a timed check doesn't start beside one you asked for", async () => {
      const { calls, answer } = held();
      const asked = checkForUpdates(true);
      await checkForUpdates(false);
      await answer(0, null);
      await asked;
      expect(calls).toHaveLength(1);
      expect(updates.result).toBe("gitgud is up to date.");
    });
  });

  it("a startup check only logs its error", async () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    mockCommands({
      update_check: () => {
        throw "offline";
      },
    });
    await checkForUpdates(false);
    expect(updates.result).toBeNull();
    expect(log).toHaveBeenCalled();
    log.mockRestore();
  });
});
