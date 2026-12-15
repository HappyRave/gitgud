import { describe, expect, it, vi } from "vitest";
import { overlay, swipeDrag } from "./compare";

function pointer(type: string, clientX: number) {
  const e = new MouseEvent(type, { clientX }) as PointerEvent;
  Object.defineProperty(e, "pointerId", { value: 1 });
  return e;
}

describe("swipeDrag", () => {
  it("follows the pointer across the host, within the margin, until let go", () => {
    const host = document.createElement("div");
    host.getBoundingClientRect = () => ({ left: 100, width: 200 }) as DOMRect;
    const handle = document.createElement("button");
    handle.setPointerCapture = vi.fn();
    const set = vi.fn();
    const action = swipeDrag(handle, { host: () => host, set, value: 0.5, margin: 0.05 });

    handle.dispatchEvent(pointer("pointermove", 150));
    expect(set).not.toHaveBeenCalled();
    handle.dispatchEvent(pointer("pointerdown", 150));
    handle.dispatchEvent(pointer("pointermove", 150));
    expect(set).toHaveBeenLastCalledWith(0.25);
    handle.dispatchEvent(pointer("pointermove", 400));
    expect(set).toHaveBeenLastCalledWith(0.95);
    handle.dispatchEvent(pointer("pointerup", 400));
    handle.dispatchEvent(pointer("pointermove", 200));
    expect(set).toHaveBeenCalledTimes(2);
    action.destroy();
  });

  it("arrow keys move the split from where it is shown", () => {
    const handle = document.createElement("button");
    const set = vi.fn();
    const action = swipeDrag(handle, { set, value: 0.2 });
    handle.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight" }));
    expect(set.mock.lastCall![0]).toBeCloseTo(0.22);
    action.destroy();
  });
});

describe("overlay", () => {
  it("shows two sizes at one scale, in a box that holds both", () => {
    expect(overlay({ w: 200, h: 400 }, { w: 400, h: 300 })).toEqual({
      w: 400,
      h: 400,
      before: { w: 0.5, h: 1 },
      after: { w: 1, h: 0.75 },
    });
  });

  it("lays a rescaled image over the whole of the other", () => {
    const whole = { w: 1, h: 1 };
    expect(overlay({ w: 2048, h: 1024 }, { w: 512, h: 256 })).toEqual({ w: 2048, h: 1024, before: whole, after: whole });
  });
});
