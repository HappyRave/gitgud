import { describe, expect, it, vi } from "vitest";
import { whileFresh, whileFreshAfter } from "./whileFresh";

function ask(read: Promise<number>) {
  const done = vi.fn();
  const failed = vi.fn();
  return { done, failed, stop: whileFresh(read, done, failed) };
}

const settled = () => new Promise((resolve) => setTimeout(resolve));

describe("whileFresh", () => {
  it("hands over the answer, or why there is none", async () => {
    const ok = ask(Promise.resolve(3));
    const bad = ask(Promise.reject(new Error("gone")));
    await settled();
    expect(ok.done).toHaveBeenCalledExactlyOnceWith(3);
    expect(ok.failed).not.toHaveBeenCalled();
    expect(bad.failed).toHaveBeenCalledExactlyOnceWith(new Error("gone"));
    expect(bad.done).not.toHaveBeenCalled();
  });

  it("drops both once stopped", async () => {
    const ok = ask(Promise.resolve(3));
    const bad = ask(Promise.reject(new Error("gone")));
    ok.stop();
    bad.stop();
    await settled();
    expect(ok.done).not.toHaveBeenCalled();
    expect(bad.failed).not.toHaveBeenCalled();
  });
});

describe("whileFreshAfter", () => {
  it("reads after the pause, not at all when stopped before it, and drops an answer stopped after it", async () => {
    vi.useFakeTimers();
    const read = vi.fn(() => Promise.resolve(3));
    const done = vi.fn();

    whileFreshAfter(120, read, done, vi.fn())();
    await vi.advanceTimersByTimeAsync(200);
    expect(read).not.toHaveBeenCalled();

    const stop = whileFreshAfter(120, read, done, vi.fn());
    vi.advanceTimersByTime(120);
    expect(read).toHaveBeenCalledTimes(1);
    stop();
    await vi.advanceTimersByTimeAsync(0);
    expect(done).not.toHaveBeenCalled();

    whileFreshAfter(120, read, done, vi.fn());
    await vi.advanceTimersByTimeAsync(120);
    expect(done).toHaveBeenCalledExactlyOnceWith(3);
  });
});
