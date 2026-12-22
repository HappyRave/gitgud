import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import Splitter from "./Splitter.svelte";

describe("Splitter", () => {
  it("tracks vertical pointer drags and cleans up body styles", async () => {
    let width = 210;
    const onmove = vi.fn((from: number, d: number) => (width = from + d));
    const onreset = vi.fn();
    render(Splitter<number>, { orientation: "vertical", label: "Resize sidebar", measure: () => width, onmove, onreset });

    const sep = screen.getByRole("separator", { name: "Resize sidebar" });
    await fireEvent.pointerDown(sep, { button: 0, clientX: 200, pointerId: 1 });
    expect(sep).toHaveClass("dragging");
    expect(document.body.style.cursor).toBe("col-resize");

    await fireEvent.pointerMove(window, { clientX: 245, pointerId: 1 });
    await fireEvent.pointerMove(window, { clientX: 250, pointerId: 1 });
    expect(onmove.mock.calls).toEqual([
      [210, 45],
      [210, 50],
    ]);

    await fireEvent.pointerUp(window, { pointerId: 1 });
    expect(sep).not.toHaveClass("dragging");
    expect(document.body.style.cursor).toBe("");

    await fireEvent.dblClick(sep);
    expect(onreset).toHaveBeenCalledTimes(1);
  });

  it("supports keyboard stepping and Home reset for horizontal separators", async () => {
    let height = 100;
    const onmove = vi.fn((from: number, d: number) => (height = from + d));
    const onreset = vi.fn();
    render(Splitter<number>, { orientation: "horizontal", label: "Resize file list", measure: () => height, onmove, onreset });

    const sep = screen.getByRole("separator", { name: "Resize file list" });
    await fireEvent.keyDown(sep, { key: "ArrowDown" });
    await fireEvent.keyDown(sep, { key: "ArrowUp" });
    await fireEvent.keyDown(sep, { key: "Home" });

    expect(onmove.mock.calls).toEqual([
      [100, 16],
      [116, -16],
    ]);
    expect(onreset).toHaveBeenCalledTimes(1);
  });
});
