import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LayoutMorph, lerpBox, offBox, type Box } from "./layoutMorph";

describe("boxes", () => {
  it("interpolates every edge", () => {
    expect(lerpBox({ x: 0, y: 0, w: 100, h: 50 }, { x: 100, y: 20, w: 300, h: 150 }, 0.5)).toEqual({ x: 50, y: 10, w: 200, h: 100 });
  });

  it("puts a missing pane just outside the container", () => {
    const b = { x: 10, y: 20, w: 200, h: 100 };
    expect(offBox("left", b, 500)).toEqual({ x: -200, y: 20, w: 200, h: 100 });
    expect(offBox("above", b, 500)).toEqual({ x: 10, y: -100, w: 200, h: 100 });
    expect(offBox("below", b, 500)).toEqual({ x: 10, y: 500, w: 200, h: 100 });
  });
});

describe("LayoutMorph", () => {
  let frames: FrameRequestCallback[] = [];
  let now = 1000;
  const boxes = new Map<Element, Box | null>();

  function rectOf(el: Element): DOMRect {
    // A morphing pane is where its variables say; otherwise where the "layout" (the map) puts it.
    const html = el as HTMLElement;
    if (html.hasAttribute("data-morph")) {
      const v = (n: string) => parseFloat(html.style.getPropertyValue(`--morph-${n}`));
      return new DOMRect(v("x"), v("y"), v("w"), v("h"));
    }
    const b = boxes.get(el);
    return b ? new DOMRect(b.x, b.y, b.w, b.h) : new DOMRect(0, 0, 0, 0);
  }

  beforeEach(() => {
    frames = [];
    now = 1000;
    boxes.clear();
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
    vi.stubGlobal("cancelAnimationFrame", () => {});
    vi.spyOn(performance, "now").mockImplementation(() => now);
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      return this.id === "c" ? new DOMRect(0, 0, 800, 600) : rectOf(this);
    });
    vi.spyOn(Element.prototype, "getClientRects").mockImplementation(function (this: Element) {
      const hidden = this.id !== "c" && !(this as HTMLElement).hasAttribute("data-morph") && !boxes.get(this);
      return (hidden ? [] : [rectOf(this)]) as unknown as DOMRectList;
    });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  });

  function setup() {
    document.body.innerHTML = `<div id="c"><nav id="side"></nav><section id="hist"></section><aside id="insp"></aside></div>`;
    const el = (id: string) => document.getElementById(id) as HTMLElement;
    const morph = new LayoutMorph({
      container: () => el("c"),
      items: () => [
        { el: el("side"), off: "left" },
        { el: el("hist"), off: "above" },
        { el: el("insp"), off: "below" },
      ],
    });
    return { el, morph };
  }
  const run = (at: number) => {
    now = at;
    const pending = frames;
    frames = [];
    pending.forEach((f) => f(at));
  };
  const box = (el: HTMLElement) => ["x", "y", "w", "h"].map((n) => parseFloat(el.style.getPropertyValue(`--morph-${n}`)));

  it("starts on the old boxes, eases to the new ones, then hands the panes back to the layout", () => {
    const { el, morph } = setup();
    boxes.set(el("side"), { x: 0, y: 0, w: 200, h: 600 });
    boxes.set(el("hist"), { x: 200, y: 0, w: 300, h: 600 });
    boxes.set(el("insp"), { x: 500, y: 0, w: 300, h: 600 });
    morph.capture();
    // The drawer layout: the sidebar is gone, history takes its room.
    boxes.set(el("side"), null);
    boxes.set(el("hist"), { x: 0, y: 0, w: 500, h: 600 });
    morph.play();

    expect(morph.running).toBe(true);
    expect(box(el("hist"))).toEqual([200, 0, 300, 600]);
    expect(el("side").getAttribute("data-morph")).toBe("shown");

    run(1130);
    const [x, , w] = box(el("hist"));
    expect(x).toBeGreaterThan(0);
    expect(x).toBeLessThan(200);
    expect(w).toBeGreaterThan(300);
    // The sidebar leaves to the left, at its own size.
    expect(box(el("side"))[0]).toBeLessThan(0);

    run(1260);
    expect(morph.running).toBe(false);
    expect(el("hist").hasAttribute("data-morph")).toBe(false);
    expect(el("hist").style.getPropertyValue("--morph-x")).toBe("");
    expect(el("c").hasAttribute("data-morph-clip")).toBe(false);
  });

  it("follows the layout while it changes under the motion (a window still being resized)", () => {
    const { el, morph } = setup();
    boxes.set(el("hist"), { x: 0, y: 0, w: 400, h: 600 });
    boxes.set(el("insp"), { x: 400, y: 0, w: 400, h: 600 });
    morph.capture();
    boxes.set(el("hist"), { x: 0, y: 0, w: 800, h: 250 });
    boxes.set(el("insp"), { x: 0, y: 250, w: 800, h: 350 });
    morph.play();
    run(1100);
    boxes.set(el("insp"), { x: 0, y: 300, w: 800, h: 300 });
    window.dispatchEvent(new Event("resize"));
    run(1258);
    // Nothing to snap to at the end: the last frames close on the layout's new box.
    expect(box(el("insp"))[1]).toBeCloseTo(300, 0);
    run(1260);
    expect(morph.running).toBe(false);
  });

  it("turns from where the panes are when the layout changes again mid-way", () => {
    const { el, morph } = setup();
    boxes.set(el("hist"), { x: 0, y: 0, w: 400, h: 600 });
    morph.capture();
    boxes.set(el("hist"), { x: 0, y: 0, w: 800, h: 600 });
    morph.play();
    run(1130);
    const mid = box(el("hist"))[2];
    morph.capture();
    boxes.set(el("hist"), { x: 0, y: 0, w: 400, h: 600 });
    morph.play();
    expect(box(el("hist"))[2]).toBe(mid);
  });

  it("does nothing when no pane moved", () => {
    const { el, morph } = setup();
    boxes.set(el("hist"), { x: 0, y: 0, w: 400, h: 600 });
    morph.capture();
    morph.play();
    expect(morph.running).toBe(false);
    expect(frames).toHaveLength(0);
  });

  it("caches target measurements across frames until resize", () => {
    const { el, morph } = setup();
    const container = el("c");
    const rectSpy = vi.spyOn(container, "getBoundingClientRect");
    boxes.set(el("hist"), { x: 0, y: 0, w: 400, h: 600 });
    morph.capture();
    boxes.set(el("hist"), { x: 0, y: 0, w: 800, h: 600 });
    morph.play();

    const afterPlay = rectSpy.mock.calls.length;
    run(1100);
    run(1180);
    expect(rectSpy.mock.calls.length).toBe(afterPlay);
    morph.stop();
  });
});
