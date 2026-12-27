import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Composition, DiskSpace } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import { RepoComposition, SETTLE_MS } from "./composition.svelte";
import { DiskReadings } from "./disk.svelte";

const made = (bytes: number): Composition => ({ code: [{ name: "Rust", bytes, files: 1 }], kinds: [], lfsFiles: 0, missing: 0 });
const space = (gitBytes: number): DiskSpace => ({ ignored: [], looseBytes: 0, gitBytes, unread: 0 });

describe("RepoComposition", () => {
  let stop = () => {};
  let repo = $state<{ id: number | null; head: string | null }>({ id: 1, head: "a" });

  beforeEach(() => {
    vi.useFakeTimers();
    repo = { id: 1, head: "a" };
  });
  afterEach(() => {
    stop();
    vi.useRealTimers();
  });

  function follow() {
    let it!: RepoComposition;
    stop = $effect.root(() => {
      it = new RepoComposition(
        () => repo.id,
        () => repo.head,
      );
    });
    flushSync();
    return it;
  }

  async function settle() {
    flushSync();
    await vi.advanceTimersByTimeAsync(SETTLE_MS);
  }

  it("reads once the repo has settled, and nothing without a repo", async () => {
    repo.id = null;
    const calls = mockCommands({ repo_composition: ({ id }) => made(id) });
    const composition = follow();
    await settle();
    expect(calls).toHaveLength(0);

    repo.id = 7;
    flushSync();
    await vi.advanceTimersByTimeAsync(SETTLE_MS - 1);
    expect(calls).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);
    expect(composition.value).toEqual(made(7));
  });

  it("keeps the old answer up while a new HEAD is read, once for a run of them", async () => {
    let bytes = 1;
    const calls = mockCommands({ repo_composition: () => made(bytes) });
    const composition = follow();
    await settle();

    bytes = 2;
    for (const head of ["b", "c", "d"]) {
      repo.head = head;
      flushSync();
      expect(composition.value).toEqual(made(1));
    }
    await settle();
    expect(composition.value).toEqual(made(2));
    expect(calls).toHaveLength(2);
  });

  it("never shows another repo's answer, even one that comes late", async () => {
    const answers = new Map<number, (c: Composition) => void>();
    mockCommands({ repo_composition: ({ id }) => new Promise((done) => answers.set(id, done)) });
    const composition = follow();
    await settle();

    repo.id = 2;
    await settle();
    answers.get(1)!(made(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(composition.value).toBeNull();
    answers.get(2)!(made(2));
    await vi.advanceTimersByTimeAsync(0);
    expect(composition.value).toEqual(made(2));

    repo.id = 3;
    expect(composition.value).toBeNull();
  });

  it("says why a read failed beside the last answer, and tries again", async () => {
    let fails = false;
    mockCommands({
      repo_composition: () => {
        if (fails) {
          throw "bad object";
        }
        return made(1);
      },
    });
    const composition = follow();
    await settle();
    fails = true;
    repo.head = "b";
    await settle();
    expect([composition.value, composition.error]).toEqual([made(1), "bad object"]);

    fails = false;
    composition.retry();
    await settle();
    expect(composition.error).toBeNull();
  });
});

describe("DiskReadings", () => {
  it("keeps each repo's reading apart and measures one repo once at a time", async () => {
    const answers = new Map<number, (s: DiskSpace) => void>();
    const calls = mockCommands({ repo_disk_space: ({ id }) => new Promise((done) => answers.set(id, done)) });
    const disk = new DiskReadings();
    const first = disk.measure(1);
    void disk.measure(1);
    await vi.waitFor(() => expect(answers.has(1)).toBe(true));
    expect(calls).toHaveLength(1);
    expect([disk.of(1).measuring, disk.of(2).measuring]).toEqual([true, false]);

    answers.get(1)!(space(5));
    await first;
    expect(disk.of(1)).toEqual({ measuring: false, space: space(5), error: null });
    expect(disk.of(2).space).toBeNull();
  });

  it("keeps the last reading when measuring again fails", async () => {
    let fails = false;
    mockCommands({
      repo_disk_space: () => {
        if (fails) {
          throw "git is gone";
        }
        return space(5);
      },
    });
    const disk = new DiskReadings();
    await disk.measure(1);
    fails = true;
    await disk.measure(1);
    expect(disk.of(1)).toEqual({ measuring: false, space: space(5), error: "git is gone" });
  });
});
