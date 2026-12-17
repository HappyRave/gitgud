import { describe, expect, it, vi } from "vitest";
import { dismissOnOutside } from "./dismiss";

function mountNode(attach: ReturnType<typeof dismissOnOutside>) {
  const el = document.createElement("div");
  const child = document.createElement("button");
  el.appendChild(child);
  document.body.appendChild(el);
  const cleanup = attach(el);
  return {
    el,
    child,
    unmount() {
      cleanup?.();
      el.remove();
    },
  };
}

function pointerDown(target: EventTarget) {
  target.dispatchEvent(new Event("pointerdown", { bubbles: true, cancelable: true }));
}

function escapeKey(cancelable = true, preventFirst = false) {
  const event = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable });
  if (preventFirst) {
    event.preventDefault();
  }
  window.dispatchEvent(event);
  return event;
}

describe("dismissOnOutside", () => {
  it("dismisses on outside pointerdown and ignores inside clicks", () => {
    const onDismiss = vi.fn();
    const { child, unmount } = mountNode(dismissOnOutside(onDismiss));

    pointerDown(child);
    expect(onDismiss).not.toHaveBeenCalled();

    pointerDown(document.body);
    expect(onDismiss).toHaveBeenCalledTimes(1);

    unmount();
    pointerDown(document.body);
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it("treats extra inside nodes (such as anchor triggers) as inside", () => {
    const onDismiss = vi.fn();
    const anchor = document.createElement("button");
    document.body.appendChild(anchor);
    const { unmount } = mountNode(dismissOnOutside(onDismiss, { inside: () => [anchor, null] }));

    pointerDown(anchor);
    expect(onDismiss).not.toHaveBeenCalled();

    pointerDown(document.body);
    expect(onDismiss).toHaveBeenCalledTimes(1);

    unmount();
    anchor.remove();
  });

  it("handles Escape, prevent/stop flags, defaultPrevented, and escape: false", () => {
    const onDismiss = vi.fn();
    const stopSpy = vi.spyOn(KeyboardEvent.prototype, "stopPropagation");
    const first = mountNode(
      dismissOnOutside(onDismiss, { preventEscape: true, stopEscape: true }),
    );

    const preventedBefore = escapeKey(true, true);
    expect(preventedBefore.defaultPrevented).toBe(true);
    expect(onDismiss).not.toHaveBeenCalled();

    const ev = escapeKey();
    expect(ev.defaultPrevented).toBe(true);
    expect(stopSpy).toHaveBeenCalledTimes(1);
    expect(onDismiss).toHaveBeenCalledTimes(1);
    first.unmount();
    stopSpy.mockRestore();

    const noEscape = vi.fn();
    const second = mountNode(dismissOnOutside(noEscape, { escape: false }));
    escapeKey();
    expect(noEscape).not.toHaveBeenCalled();
    second.unmount();
  });

  it("does nothing while active returns false", () => {
    let active = false;
    const onDismiss = vi.fn();
    const { unmount } = mountNode(dismissOnOutside(onDismiss, { active: () => active }));

    pointerDown(document.body);
    escapeKey();
    expect(onDismiss).not.toHaveBeenCalled();

    active = true;
    pointerDown(document.body);
    expect(onDismiss).toHaveBeenCalledTimes(1);
    unmount();
  });
});
