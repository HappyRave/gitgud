import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MediaClock } from "./mediaClock.svelte";

function player(duration: number) {
  return {
    currentTime: 0,
    duration,
    ended: false,
    paused: true,
    play: vi.fn(function (this: { paused: boolean }) {
      this.paused = false;
      return Promise.resolve();
    }),
    pause: vi.fn(function (this: { paused: boolean }) {
      this.paused = true;
    }),
  } as unknown as HTMLMediaElement & { play: ReturnType<typeof vi.fn> };
}

describe("MediaClock", () => {
  let frames: FrameRequestCallback[] = [];
  const nextFrame = () => frames.shift()?.(0);

  beforeEach(() => {
    frames = [];
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
    vi.stubGlobal("cancelAnimationFrame", () => (frames = []));
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("reports a player that can't play, not one paused before it began", async () => {
    const lead = player(10);
    const onfail = vi.fn();
    const clock = new MediaClock({ players: () => [lead], span: () => 10, onfail });
    lead.play.mockRejectedValueOnce(new DOMException("interrupted by pause()", "AbortError"));
    clock.start();
    clock.stop();
    clock.start();
    await new Promise((r) => setTimeout(r));
    expect(onfail).not.toHaveBeenCalled();
    expect(clock.playing).toBe(true);
    clock.stop();
    lead.play.mockRejectedValueOnce(new DOMException("no codec", "NotSupportedError"));
    clock.start();
    await vi.waitFor(() => expect(onfail).toHaveBeenCalledTimes(1));
    expect(clock.playing).toBe(false);
  });

  it("follows the lead, keeps followers within the drift, and stops at the end", () => {
    const lead = player(10);
    const follower = player(12);
    const clock = new MediaClock({ players: () => [lead, follower], span: () => 12 });

    clock.start();
    expect(clock.playing).toBe(true);
    expect(lead.play).toHaveBeenCalled();

    lead.currentTime = 2;
    follower.currentTime = 2.05;
    nextFrame();
    expect(clock.time).toBe(2);
    expect(follower.currentTime).toBe(2.05);

    lead.currentTime = 3;
    nextFrame();
    expect(follower.currentTime).toBe(3);

    (lead as { ended: boolean }).ended = true;
    nextFrame();
    expect(clock.playing).toBe(true);
    follower.currentTime = 11;
    nextFrame();
    expect(clock.time).toBe(11);
    (follower as { ended: boolean }).ended = true;
    nextFrame();
    expect(clock.playing).toBe(false);
    expect(frames).toHaveLength(0);
  });

  it("starts again from the top after the end, and seeks within the longest version", () => {
    const lead = player(5);
    const clock = new MediaClock({ players: () => [lead], span: () => 8 });
    clock.time = 5;
    clock.start();
    expect(lead.currentTime).toBe(0);
    clock.stop();

    clock.seek(20);
    expect(clock.time).toBe(8);
    expect(lead.currentTime).toBe(5);
    clock.seek(-1);
    expect(clock.time).toBe(0);
  });

  it("plays again from the top when it ended between two frames", () => {
    const lead = player(5);
    const clock = new MediaClock({ players: () => [lead], span: () => 5 });
    clock.start();
    lead.currentTime = 4.9;
    nextFrame();
    (lead as { ended: boolean }).ended = true;
    nextFrame();
    expect(clock.time).toBe(5);
    clock.start();
    expect(lead.currentTime).toBe(0);
  });

  it("reports a refused play of the lead and stops", async () => {
    const lead = player(5);
    lead.play.mockImplementation(() => Promise.reject(new Error("no codec")));
    const onfail = vi.fn();
    const clock = new MediaClock({ players: () => [lead], span: () => 5, onfail });
    clock.start();
    await Promise.resolve();
    await Promise.resolve();
    expect(onfail).toHaveBeenCalled();
    expect(clock.playing).toBe(false);
  });
});
