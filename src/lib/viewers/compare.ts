export interface SwipeDrag {
  /** The element the split is measured across; by default the handle's swipe line's parent. */
  host?: () => HTMLElement | null | undefined;
  set: (split: number) => void;
  /** The split shown now: where the arrow keys move it from. */
  value: number;
  /** Closest the split gets to either edge, as a share of the host's width. */
  margin?: number;
}

/** Drags a swipe handle: the split follows the pointer across `host` until it is let go. */
export function swipeDrag(handle: HTMLElement, opts: SwipeDrag) {
  let current = opts;
  const clamp = (v: number) => {
    const m = current.margin ?? 0.02;
    return Math.min(1 - m, Math.max(m, v));
  };
  const apply = (v: number) => current.set(clamp(v));
  const move = (e: PointerEvent) => {
    const host = current.host ? current.host() : handle.parentElement?.parentElement;
    if (!host) {
      return;
    }
    const r = host.getBoundingClientRect();
    if (r.width <= 0) {
      return;
    }
    apply((e.clientX - r.left) / r.width);
  };
  const up = () => {
    handle.removeEventListener("pointermove", move);
    handle.removeEventListener("pointerup", up);
    handle.removeEventListener("pointercancel", up);
    handle.removeEventListener("lostpointercapture", up);
  };
  const down = (e: PointerEvent) => {
    handle.setPointerCapture?.(e.pointerId);
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up, { once: true });
    handle.addEventListener("pointercancel", up, { once: true });
    handle.addEventListener("lostpointercapture", up, { once: true });
  };
  const onkey = (e: KeyboardEvent) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") {
      return;
    }
    e.preventDefault();
    const step = e.shiftKey ? 0.1 : 0.02;
    apply(current.value + (e.key === "ArrowLeft" ? -step : step));
  };
  handle.addEventListener("pointerdown", down);
  handle.addEventListener("keydown", onkey);
  return {
    update(next: SwipeDrag) {
      current = next;
    },
    destroy() {
      handle.removeEventListener("pointerdown", down);
      handle.removeEventListener("keydown", onkey);
      up();
    },
  };
}

/** How two versions of a 2D view are shown. */
export type FlatMode = "side" | "swipe" | "onion";

export const FLAT_MODES: [FlatMode, string][] = [
  ["side", "Side by side"],
  ["swipe", "Swipe"],
  ["onion", "Onion"],
];
