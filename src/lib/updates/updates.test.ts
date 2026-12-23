import { beforeEach, describe, expect, it, vi } from "vitest";
import type { UpdateInfo } from "$lib/api";
import { prefs } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import { checkForUpdates, dismissOffer, scheduleUpdateChecks, skipOffer, updates } from "./updates.svelte";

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
