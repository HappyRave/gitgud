import { describe, expect, it, vi } from "vitest";
import { Failure } from "$lib/failure";
import type { ModelSide } from "$lib/model/open";
import { VersionLoad, VersionPair, versionKey } from "./sides.svelte";

const HEAD: ModelSide = { label: "HEAD", at: { at: "head" } };
const DISK: ModelSide = { label: "On disk", at: { at: "worktree" } };

describe("VersionPair", () => {
  it("shows both versions, and the before's failure in its own slot", async () => {
    const pair = new VersionPair<string>(async (side) => {
      if (side === HEAD) {
        throw new Failure("a.wav's LFS object isn't here", "notDownloaded");
      }
      return side.label;
    });
    await pair.load(HEAD, DISK);
    expect([pair.before, pair.after, pair.beforeError?.kind, pair.error]).toEqual([null, "On disk", "notDownloaded", null]);
  });

  it("has nothing to show when the after version fails, and releases the before", async () => {
    const release = vi.fn();
    const pair = new VersionPair<string>(async (side) => {
      if (side === DISK) {
        throw new Error("gone");
      }
      return side.label;
    }, release);
    await pair.load(HEAD, DISK);
    expect([pair.after, pair.error?.message]).toEqual([null, "gone"]);
    expect(release).toHaveBeenCalledWith("HEAD");
  });

  it("aborts a superseded load and releases what it opened", async () => {
    const release = vi.fn();
    const signals: AbortSignal[] = [];
    let finishFirst!: () => void;
    const pair = new VersionPair<string>((side, _key, signal) => {
      signals.push(signal);
      return signals.length === 1 ? new Promise((resolve) => (finishFirst = () => resolve("old"))) : Promise.resolve(side.label);
    }, release);
    const first = pair.load(null, DISK);
    await pair.load(null, HEAD);
    expect(signals[0].aborted).toBe(true);
    finishFirst();
    await first;
    expect(pair.after).toBe("HEAD");
    expect(release).toHaveBeenCalledWith("old");
  });

  it("clear aborts and releases what is shown", async () => {
    const release = vi.fn();
    const pair = new VersionPair<string>(async (side) => side.label, release);
    await pair.load(HEAD, DISK);
    pair.clear();
    expect(release.mock.calls.flat()).toEqual(["HEAD", "On disk"]);
    expect(pair.after).toBeNull();
  });
});

describe("versionKey", () => {
  it("changes with any part that names the versions", () => {
    const key = versionKey(1, "a.wav", 0, HEAD, DISK);
    expect(versionKey(1, "a.wav", 0, HEAD, DISK)).toBe(key);
    expect(versionKey(1, "a.wav", 1, HEAD, DISK)).not.toBe(key);
    expect(versionKey(1, "a.wav", 0, null, DISK)).not.toBe(key);
  });
});

describe("VersionLoad", () => {
  it("ignores stale responses when superseded by a newer load", async () => {
    const loader = new VersionLoad<string>();
    let resolveFirst!: (v: string) => void;
    const first = loader.load(() => new Promise((r) => (resolveFirst = r)));
    const second = loader.load(() => Promise.resolve("fresh"));
    await second;
    resolveFirst("stale");
    expect(await first).toBeNull();
    expect(loader.data).toBe("fresh");
    expect(loader.error).toBeNull();
    expect(loader.loading).toBe(false);
  });

  it("captures errors and clears cleanly", async () => {
    const loader = new VersionLoad<string>();
    await loader.load(() => Promise.reject(new Error("boom")));
    expect(loader.data).toBeNull();
    expect(loader.error?.message).toBe("boom");
    expect(loader.loading).toBe(false);
    loader.clear();
    expect(loader.error).toBeNull();
  });
});
