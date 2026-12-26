import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { scanFrames } from "./frameScan";

/** Seconds, and the grey a frame shows at a time. */
type Clip = { duration: number; grey: (t: number) => number };

let clips: Record<string, Clip>;
let players: FakeVideo[];
let drawn: number;

class FakeVideo extends EventTarget {
  src = "";
  readyState = 0;
  videoWidth = 160;
  videoHeight = 90;
  error: { message: string } | null = null;
  load = vi.fn();
  #time = 0;
  get duration() {
    return clips[this.src].duration;
  }
  get currentTime() {
    return this.#time;
  }
  set currentTime(t: number) {
    this.#time = t;
    this.readyState = 2;
    queueMicrotask(() => this.dispatchEvent(new Event("seeked")));
  }
  removeAttribute(name: string) {
    if (name === "src") {
      this.src = "";
    }
  }
}

beforeEach(() => {
  players = [];
  const canvas = {
    getContext: () => ({
      drawImage: (v: FakeVideo) => (drawn = clips[v.src].grey(v.currentTime)),
      getImageData: () => ({ data: new Uint8ClampedArray(16).fill(drawn) }),
    }),
  };
  vi.spyOn(document, "createElement").mockImplementation((tag: string) => {
    if (tag === "canvas") {
      return canvas as unknown as HTMLElement;
    }
    const video = new FakeVideo();
    players.push(video);
    queueMicrotask(() => video.dispatchEvent(new Event("loadedmetadata")));
    return video as unknown as HTMLElement;
  });
});

afterEach(() => {
  vi.restoreAllMocks();
});

it("marks where the frames differ on the longer video's bar, and lets both players go", async () => {
  clips = { a: { duration: 10, grey: () => 0 }, b: { duration: 20, grey: (t) => (t >= 5 ? 200 : 0) } };
  const progress = vi.fn();
  const spans = await scanFrames("a", "b", { fps: 1, signal: new AbortController().signal, onprogress: progress });
  expect(spans).toEqual([[0.25, 0.5]]);
  expect(progress.mock.calls.at(0)).toEqual([0, 10]);
  expect(progress.mock.calls.at(-1)).toEqual([10, 10]);
  expect(players.map((p) => p.src)).toEqual(["", ""]);
  expect(players.every((p) => p.load.mock.calls.length === 1)).toBe(true);
});

it("finds nothing in a video without a length", async () => {
  clips = { a: { duration: Infinity, grey: () => 0 }, b: { duration: 20, grey: () => 9 } };
  expect(await scanFrames("a", "b", { fps: 1, signal: new AbortController().signal, onprogress: vi.fn() })).toEqual([]);
});

it("stops on the abort, and on a player's error", async () => {
  clips = { a: { duration: 10, grey: () => 0 }, b: { duration: 10, grey: () => 0 } };
  const run = new AbortController();
  const cancelled = scanFrames("a", "b", { fps: 1, signal: run.signal, onprogress: (done) => done === 2 && run.abort(new Error("cancelled")) });
  await expect(cancelled).rejects.toThrow("cancelled");

  const broken = scanFrames("a", "b", {
    fps: 1,
    signal: new AbortController().signal,
    onprogress: () => {
      const earlier = players.at(-2)!;
      earlier.error = { message: "decode failed" };
      queueMicrotask(() => earlier.dispatchEvent(new Event("error")));
    },
  });
  await expect(broken).rejects.toThrow("decode failed");
  expect(players.map((p) => p.src)).toEqual(["", "", "", ""]);
});
