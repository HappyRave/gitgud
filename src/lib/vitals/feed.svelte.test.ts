import { afterEach, describe, expect, it, vi } from "vitest";
import { mockCommands } from "$lib/test/ipc";
import { vitalsSample } from "$lib/test/vitals";
import { INTERVAL_MS, KEEP_MS, VitalsFeed } from "./feed.svelte";

const asked = (calls: ReturnType<typeof mockCommands>) => calls.map((c) => (c.args as { since: number }).since);

describe("VitalsFeed", () => {
  afterEach(() => vi.restoreAllMocks());

  it("asks for what is new while someone watches, and stops with the last one", async () => {
    vi.useFakeTimers();
    let at = 0;
    const calls = mockCommands({ vitals: () => ({ samples: [vitalsSample({ at: (at += 2000) })], traffic: [] }) });
    const feed = new VitalsFeed();
    const stopA = feed.subscribe();
    const stopB = feed.subscribe();
    await vi.advanceTimersByTimeAsync(INTERVAL_MS * 2);
    expect(asked(calls)).toEqual([0, 2000, 4000]);
    expect(feed.samples.map((s) => s.at)).toEqual([2000, 4000, 6000]);
    expect(feed.latest?.at).toBe(6000);

    stopA();
    await vi.advanceTimersByTimeAsync(INTERVAL_MS);
    expect(calls).toHaveLength(4);
    stopB();
    await vi.advanceTimersByTimeAsync(INTERVAL_MS * 5);
    expect(calls).toHaveLength(4);
  });

  it("keeps an hour, and drops a sample it already has", async () => {
    const answers = [
      [vitalsSample({ at: 1000 }), vitalsSample({ at: 5000 })],
      [vitalsSample({ at: 5000 }), vitalsSample({ at: KEEP_MS + 2000 })],
    ];
    mockCommands({ vitals: () => ({ samples: answers.shift()!, traffic: [] }) });
    const feed = new VitalsFeed();
    await feed.tick();
    await feed.tick();
    expect(feed.samples.map((s) => s.at)).toEqual([5000, KEEP_MS + 2000]);
  });

  it("asks nothing while the window is hidden, and at once when it shows again", async () => {
    vi.useFakeTimers();
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    const calls = mockCommands({ vitals: () => ({ samples: [], traffic: [] }) });
    const stop = new VitalsFeed().subscribe();
    await vi.advanceTimersByTimeAsync(INTERVAL_MS * 3);
    expect(calls).toHaveLength(0);

    visibility.mockReturnValue("visible");
    document.dispatchEvent(new Event("visibilitychange"));
    expect(calls).toHaveLength(1);
    stop();
    document.dispatchEvent(new Event("visibilitychange"));
    expect(calls).toHaveLength(1);
  });

  it("reports a failure, keeps the history, and recovers", async () => {
    let fails = false;
    let at = 0;
    mockCommands({
      vitals: () => {
        if (fails) {
          throw "cannot read processes";
        }
        return { samples: [vitalsSample({ at: ++at })], traffic: [] };
      },
    });
    const feed = new VitalsFeed();
    await feed.tick();
    fails = true;
    await feed.tick();
    expect(feed.error).toBe("cannot read processes");
    expect(feed.samples).toHaveLength(1);
    fails = false;
    await feed.tick();
    expect(feed.error).toBeNull();
    expect(feed.samples).toHaveLength(2);
  });
});
