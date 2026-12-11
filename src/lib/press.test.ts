import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PRESS_SINK, installPress, rippleGeometry, rippleKind } from "./press";

function html(markup: string): HTMLElement {
  const host = document.createElement("div");
  host.innerHTML = markup;
  document.body.append(host);
  return host;
}

describe("rippleKind", () => {
  const kind = (markup: string, pick = "button") => rippleKind(html(markup).querySelector(pick)!);

  it("draws over a plain or primary button's box", () => {
    expect(kind("<button>Fetch</button>")).toBe("box");
    expect(kind('<button class="pri">Commit</button>')).toBe("box");
    expect(kind('<button class="ghost"><span class="icon"></span>Undo</button>')).toBe("box");
  });

  it("draws flush in list rows and segmented frames", () => {
    expect(kind('<button class="it">a.txt</button>')).toBe("flush");
    expect(kind('<span class="seg"><button>List</button></span>')).toBe("flush");
    expect(kind('<button class="tbtn">Swipe</button>')).toBe("flush");
  });

  it("draws around a line of text for links and bare text", () => {
    expect(kind('<button class="link">Show all</button>')).toBe("text");
    expect(kind('<button class="bare">origin/main</button>')).toBe("text");
  });

  it("draws a circle around a borderless icon-only button", () => {
    expect(kind('<button class="ghost icon"><span class="icon"><svg></svg></span></button>')).toBe("free");
    expect(kind('<button class="bare"><svg></svg></button>')).toBe("free");
    expect(kind('<button class="sm"><svg></svg></button>')).toBe("box");
  });
});

describe("rippleGeometry", () => {
  it("starts small at the press point and ends centred, covering the corners with its solid part", () => {
    const g = rippleGeometry(100, 24, 10, 6, false, false);
    expect(g.radius * 0.8).toBeCloseTo(Math.hypot(100, 24) / 2);
    expect(g.from.x + g.radius).toBe(10);
    expect(g.from.y + g.radius).toBe(6);
    expect(g.from.scale * g.radius * 2).toBeCloseTo(24 * 0.6);
    expect(g.to.x + g.radius).toBe(50);
    expect(g.to.y + g.radius).toBe(12);
  });

  it("grows a keyboard press from the centre", () => {
    const g = rippleGeometry(80, 20, null, null, false, false);
    expect(g.from.x).toBe(g.to.x);
    expect(g.from.y).toBe(g.to.y);
    expect(g.from.scale).toBeLessThan(1);
  });

  it("keeps a borderless ripple inside its circle, from the centre", () => {
    const g = rippleGeometry(32, 32, 3, 3, true, false);
    expect(g.radius).toBe(16);
    expect(g.from).toEqual({ x: 0, y: 0, scale: 0.3 });
    expect(g.to).toEqual({ x: 0, y: 0 });
  });

  it("shows the whole tint at once under reduced motion", () => {
    const g = rippleGeometry(100, 24, 10, 6, false, true);
    expect(g.from).toEqual({ ...g.to, scale: 1 });
  });
});

describe("installPress", () => {
  let uninstall: () => void;
  beforeEach(() => {
    vi.useFakeTimers();
    uninstall = installPress(document);
  });
  afterEach(() => {
    uninstall();
    vi.useRealTimers();
    document.body.innerHTML = "";
  });

  const down = (el: Element, button = 0) =>
    el.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, button, clientX: 4, clientY: 4 }));
  const up = () => document.dispatchEvent(new MouseEvent("pointerup", { bubbles: true }));
  const dots = (b: Element) => b.querySelectorAll(":scope > .ripple > span").length;

  it("sets the sink switch on the root, and takes it off on uninstall", () => {
    expect(document.documentElement.hasAttribute("data-press-sink")).toBe(PRESS_SINK);
    uninstall();
    expect(document.documentElement.hasAttribute("data-press-sink")).toBe(false);
    uninstall = installPress(document);
  });

  it("ripples a button pressed anywhere inside, and clears up once released and faded", async () => {
    const b = html('<button class="pri"><span class="icon"></span>Commit</button>').querySelector("button")!;
    down(b.querySelector(".icon")!);
    const host = b.querySelector(":scope > .ripple")!;
    expect(host.className).toBe("ripple box");
    expect(host.getAttribute("aria-hidden")).toBe("true");
    expect(dots(b)).toBe(1);

    up();
    vi.advanceTimersByTime(300);
    await vi.waitFor(() => expect(b.querySelector(".ripple")).toBeNull());
  });

  it("keeps the ripple while held, and lets quick presses stack", () => {
    const b = html("<button>Fetch</button>").querySelector("button")!;
    down(b);
    vi.advanceTimersByTime(5000);
    expect(dots(b)).toBe(1);
    up();
    down(b);
    expect(dots(b)).toBe(2);
    expect(b.querySelectorAll(".ripple")).toHaveLength(1);
  });

  it("leaves disabled buttons, drag handles, other mouse buttons and non-buttons alone", () => {
    const root = html(
      '<button disabled>Off</button><button class="handle">⇔</button><button id="r">Right</button><div class="x">Text</div>',
    );
    root.querySelectorAll("button:not(#r), .x").forEach((el) => down(el));
    down(root.querySelector("#r")!, 2);
    expect(root.querySelector(".ripple")).toBeNull();
  });

  it("ripples Space and Enter from the centre until the key comes up", async () => {
    const b = html('<button class="link">Show all</button>').querySelector("button")!;
    b.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    b.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, repeat: true }));
    b.dispatchEvent(new KeyboardEvent("keydown", { key: "a", bubbles: true }));
    expect(b.querySelector(".ripple")?.className).toBe("ripple text");
    expect(dots(b)).toBe(1);

    document.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", bubbles: true }));
    vi.advanceTimersByTime(300);
    await vi.waitFor(() => expect(b.querySelector(".ripple")).toBeNull());
  });

  it("releases a press when the window loses focus to a native dialog", async () => {
    const b = html("<button>Open repository…</button>").querySelector("button")!;
    down(b);
    window.dispatchEvent(new Event("blur"));
    vi.advanceTimersByTime(300);
    await vi.waitFor(() => expect(b.querySelector(".ripple")).toBeNull());
  });

  it("positions a static button only while its ripple lives, so the ripple can't spread past it", async () => {
    const b = html('<button style="all: unset">Push origin/main</button>').querySelector("button")!;
    down(b);
    expect(b.style.position).toBe("relative");
    up();
    vi.advanceTimersByTime(300);
    await vi.waitFor(() => expect(b.querySelector(".ripple")).toBeNull());
    expect(b.style.position).toBe("");
  });

  it("ripples the surface a button names, and logs when it isn't there", () => {
    const root = html(
      '<div class="tabwrap"><button data-ripple-on=".tabwrap">boat</button><button class="bare cls"><svg></svg></button></div>' +
        '<button id="lost" data-ripple-on=".nowhere">lost</button>',
    );
    down(root.querySelector("[data-ripple-on]")!);
    expect(root.querySelector(".tabwrap > .ripple")?.className).toBe("ripple box");
    down(root.querySelector(".cls")!);
    expect(root.querySelector(".cls > .ripple")?.className).toBe("ripple free");

    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    down(root.querySelector("#lost")!);
    expect(error).toHaveBeenCalledOnce();
    expect(root.querySelector("#lost > .ripple")).not.toBeNull();
    error.mockRestore();
  });

  it("sizes a borderless circle from its button", () => {
    const b = html('<button class="ghost icon"><svg></svg></button>').querySelector("button")!;
    Object.defineProperty(b, "offsetWidth", { value: 24 });
    Object.defineProperty(b, "offsetHeight", { value: 24 });
    down(b);
    const host = b.querySelector<HTMLElement>(".ripple")!;
    expect(host.className).toBe("ripple free");
    expect(host.style.getPropertyValue("--ripple-d")).toBe("32px");
  });
});
