import { FOLD_MS, foldEase, reducedMotion } from "./motion";

/** Where a pane that has no box in one of the layouts comes from or goes to. */
export type Off = "left" | "above" | "below";
export interface MorphItem {
  el: HTMLElement;
  off?: Off;
}
export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

export function lerpBox(a: Box, b: Box, t: number): Box {
  return { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t, w: a.w + (b.w - a.w) * t, h: a.h + (b.h - a.h) * t };
}

/** `box`, moved just out of a container `height` px tall on the `off` side. */
export function offBox(off: Off, box: Box, height: number): Box {
  if (off === "left") {
    return { ...box, x: -box.w };
  }
  return { ...box, y: off === "above" ? -box.h : height };
}

const sameBox = (a: Box | null, b: Box | null) =>
  a === b || (!!a && !!b && Math.abs(a.x - b.x) < 0.5 && Math.abs(a.y - b.y) < 0.5 && Math.abs(a.w - b.w) < 0.5 && Math.abs(a.h - b.h) < 0.5);

function measure(el: HTMLElement, c: HTMLElement, base: DOMRect): Box | null {
  if (el.getClientRects().length === 0) {
    return null;
  }
  const r = el.getBoundingClientRect();
  return { x: r.left - base.left - c.clientLeft, y: r.top - base.top - c.clientTop, w: r.width, h: r.height };
}

const VARS = ["--morph-x", "--morph-y", "--morph-w", "--morph-h"];

/**
 * Glides a container's panes from one layout to the next (R15). `capture()` before the DOM change,
 * `play()` after it. While it runs, each pane is absolutely placed (`[data-morph]` in app.css) on a
 * box between where it was and where the layout puts it now; target boxes are cached and re-measured
 * when the container or window resizes so nothing jumps at the end. A new layout mid-way starts from
 * wherever the panes are.
 */
export class LayoutMorph {
  #items: MorphItem[] = [];
  #from = new Map<HTMLElement, Box | null>();
  #fromHeight = 0;
  #captured = false;
  #start = 0;
  #frame = 0;
  #container: HTMLElement | null = null;
  #hidden: HTMLElement[] = [];
  #to: Map<HTMLElement, Box | null> | null = null;
  #toHeight = 0;
  #ro: ResizeObserver | null = null;
  #invalidate = () => {
    this.#to = null;
  };

  constructor(
    private readonly opts: {
      container: () => HTMLElement | null;
      items: () => MorphItem[];
      /** Other children hidden while the panes move and faded back in after (splitters). */
      hide?: () => HTMLElement[];
      /** The container's height follows its content, eased too. */
      sizeContainer?: boolean;
      duration?: number;
    },
  ) {}

  get running(): boolean {
    return this.#container !== null;
  }

  capture(): void {
    this.#captured = false;
    const c = this.opts.container();
    if (!c || !c.isConnected || reducedMotion()) {
      return;
    }
    const base = c.getBoundingClientRect();
    this.#from = new Map(this.opts.items().map(({ el }) => [el, measure(el, c, base)]));
    this.#fromHeight = base.height;
    this.#captured = true;
  }

  play(): void {
    const c = this.opts.container();
    if (!this.#captured || !c || !c.isConnected) {
      return;
    }
    this.#captured = false;
    const items = this.opts.items();
    const targets = this.#measure(c, items);
    if (!this.running) {
      const still = items.every(({ el }) => sameBox(this.#from.get(el) ?? null, targets.boxes.get(el) ?? null));
      if (still && (!this.opts.sizeContainer || Math.abs(targets.height - this.#fromHeight) < 0.5)) {
        return;
      }
      this.#container = c;
      c.setAttribute("data-morph-clip", "");
      if (typeof ResizeObserver !== "undefined") {
        this.#ro = new ResizeObserver(this.#invalidate);
        this.#ro.observe(c);
      }
      if (typeof window !== "undefined") {
        window.addEventListener("resize", this.#invalidate);
      }
    }
    this.#to = targets.boxes;
    this.#toHeight = targets.height;
    for (const el of this.opts.hide?.() ?? []) {
      if (!this.#hidden.includes(el)) {
        el.setAttribute("data-morph-hide", "");
        this.#hidden.push(el);
      }
    }
    for (const { el } of this.#items) {
      if (!items.some((i) => i.el === el)) {
        this.#release(el);
      }
    }
    for (const { el } of items) {
      // The panes' own transitions (the drawer's slide) must not replay the move when they're released.
      el.style.transition = "none";
    }
    this.#items = items;
    this.#start = performance.now();
    this.#draw(c, 0);
    cancelAnimationFrame(this.#frame);
    this.#frame = requestAnimationFrame(this.#tick);
  }

  /** Stops at once, leaving every pane where its layout puts it. */
  stop(): void {
    cancelAnimationFrame(this.#frame);
    this.#captured = false;
    this.#ro?.disconnect();
    this.#ro = null;
    if (typeof window !== "undefined") {
      window.removeEventListener("resize", this.#invalidate);
    }
    this.#to = null;
    if (!this.running) {
      return;
    }
    const c = this.#container!;
    this.#container = null;
    for (const { el } of this.#items) {
      el.removeAttribute("data-morph");
      for (const v of VARS) {
        el.style.removeProperty(v);
      }
    }
    if (this.#items.length > 0) {
      void c.offsetWidth;
    }
    for (const { el } of this.#items) {
      el.style.removeProperty("transition");
    }
    this.#items = [];
    c.removeAttribute("data-morph-clip");
    c.removeAttribute("data-morph-size");
    c.style.removeProperty("--morph-ch");
    for (const el of this.#hidden) {
      el.removeAttribute("data-morph-hide");
      el.animate?.([{ opacity: 0 }, { opacity: 1 }], { duration: 140, easing: "ease-out" });
    }
    this.#hidden = [];
  }

  #release(el: HTMLElement) {
    el.removeAttribute("data-morph");
    for (const v of VARS) {
      el.style.removeProperty(v);
    }
    void el.offsetWidth;
    el.style.removeProperty("transition");
  }

  #tick = (now: number) => {
    const c = this.#container;
    if (!c || !c.isConnected) {
      this.stop();
      return;
    }
    const t = Math.min(1, Math.max(0, (now - this.#start) / (this.opts.duration ?? FOLD_MS)));
    this.#draw(c, t);
    if (t < 1) {
      this.#frame = requestAnimationFrame(this.#tick);
    } else {
      this.stop();
    }
  };

  /** Where the layout puts each item now: the morph lifted for a moment. */
  #measure(c: HTMLElement, items: MorphItem[]) {
    for (const { el } of items) {
      el.removeAttribute("data-morph");
    }
    if (this.opts.sizeContainer) {
      c.removeAttribute("data-morph-size");
    }
    const base = c.getBoundingClientRect();
    return { boxes: new Map(items.map(({ el }) => [el, measure(el, c, base)])), height: base.height };
  }

  #draw(c: HTMLElement, t: number) {
    const e = foldEase(t);
    if (!this.#to) {
      const measured = this.#measure(c, this.#items);
      this.#to = measured.boxes;
      this.#toHeight = measured.height;
    }
    const boxes = this.#to;
    const height = this.#toHeight;
    for (const { el, off = "below" } of this.#items) {
      const from = this.#from.get(el) ?? null;
      const to = boxes.get(el) ?? null;
      if (!from && !to) {
        continue;
      }
      const a = from ?? offBox(off, to!, this.#fromHeight);
      const b = to ?? offBox(off, from!, height);
      const box = lerpBox(a, b, e);
      el.setAttribute("data-morph", from && to ? "" : "shown");
      el.style.setProperty("--morph-x", `${box.x}px`);
      el.style.setProperty("--morph-y", `${box.y}px`);
      el.style.setProperty("--morph-w", `${box.w}px`);
      el.style.setProperty("--morph-h", `${box.h}px`);
    }
    if (this.opts.sizeContainer) {
      c.style.setProperty("--morph-ch", `${this.#fromHeight + (height - this.#fromHeight) * e}px`);
      c.setAttribute("data-morph-size", "");
    }
  }
}
