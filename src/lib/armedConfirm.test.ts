import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ArmedConfirm } from "./armedConfirm.svelte";

describe("ArmedConfirm", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("arms on first click, confirms on second click, and disarms after timeout", () => {
    const armed = new ArmedConfirm<"picked" | "all">(3000);
    expect(armed.value).toBeNull();

    expect(armed.confirm("picked")).toBe(false);
    expect(armed.isArmed("picked")).toBe(true);
    expect(armed.confirm("picked")).toBe(true);
    expect(armed.value).toBeNull();

    expect(armed.confirm("all")).toBe(false);
    vi.advanceTimersByTime(3000);
    expect(armed.value).toBeNull();
    expect(armed.confirm("all")).toBe(false);
    armed.clear();
  });

  it("switching keys resets the disarm countdown", () => {
    const armed = new ArmedConfirm<"a" | "b">(3000);
    armed.confirm("a");
    vi.advanceTimersByTime(2000);
    expect(armed.confirm("b")).toBe(false);
    vi.advanceTimersByTime(2000);
    expect(armed.isArmed("b")).toBe(true);
    expect(armed.confirm("b")).toBe(true);
  });
});
