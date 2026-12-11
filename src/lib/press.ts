// Press feedback on every button (docs/lab/press.html, BR2): a ripple from the press point in the
// button's own text colour, and the button sinking one device pixel while held (app.css).

/** Whether a held button sinks one device pixel. */
export const PRESS_SINK = true;

const GROW_MS = 300;
const FADE_MS = 220;
const FADE_IN_MS = 75;
// A quick click lets the ripple spread this far through its grow before it fades.
const FADE_AFTER = 0.75;
// A borderless ripple's circle is this much wider than its icon button.
const FREE_PAD = 8;
// The dot's edge fades from this share of its radius out.
const SOLID = 0.8;
const NEVER = ".handle, .v-swipe-handle";

/** Where a button's ripple is drawn: over its box, flush in a list or a segmented frame, around a
 *  line of text, or as a circle around a borderless icon. */
export type RippleKind = "box" | "flush" | "text" | "free";

export function rippleKind(button: Element): RippleKind {
  if (button.matches(".it, .tbtn, .seg > *")) {
    return "flush";
  }
  const label = button.textContent?.trim() ?? "";
  if (!label && button.matches(".ghost, .bare") && button.querySelector("svg, .icon")) {
    return "free";
  }
  return button.matches(".link, .bare") ? "text" : "box";
}

export interface RippleGeometry {
  radius: number;
  /** The dot's top-left and scale when it starts, then when it has grown, in the host's pixels. */
  from: { x: number; y: number; scale: number };
  to: { x: number; y: number };
}

/** A ripple in a `w` × `h` host pressed at (`x`, `y`), or from the centre when `x` is null. It ends
 *  centred and covering the host; a bounded one starts at 60 % of the host's short side. */
export function rippleGeometry(
  w: number,
  h: number,
  x: number | null,
  y: number | null,
  free: boolean,
  reduced: boolean,
): RippleGeometry {
  const radius = free ? w / 2 : Math.hypot(w, h) / 2 / SOLID;
  const to = { x: w / 2 - radius, y: h / 2 - radius };
  if (reduced) {
    return { radius, from: { ...to, scale: 1 }, to };
  }
  const px = x === null || free ? w / 2 : x;
  const py = y === null || free ? h / 2 : y;
  const scale = free || radius === 0 ? 0.3 : Math.min(1, (Math.min(w, h) * 0.6) / (radius * 2));
  return { radius, from: { x: px - radius, y: py - radius, scale }, to };
}

interface Press {
  host: HTMLElement;
  dot: HTMLElement;
  born: number;
}

// A button whose ripple should cover more than itself names that ancestor in `data-ripple-on`
// (a tab and its close button).
function surfaceOf(button: HTMLElement): HTMLElement {
  const selector = button.dataset.rippleOn;
  if (!selector) {
    return button;
  }
  const surface = button.closest<HTMLElement>(selector);
  if (!surface) {
    console.error(`gitgud: no ripple surface "${selector}" around`, button);
    return button;
  }
  return surface;
}

function hostOf(surface: HTMLElement): HTMLElement {
  const found = surface.querySelector<HTMLElement>(":scope > .ripple");
  if (found) {
    return found;
  }
  const kind = rippleKind(surface);
  const host = surface.ownerDocument.createElement("span");
  host.className = `ripple ${kind}`;
  host.setAttribute("aria-hidden", "true");
  if (kind === "free") {
    host.style.setProperty("--ripple-d", `${Math.max(surface.offsetWidth, surface.offsetHeight) + FREE_PAD}px`);
  }
  // app.css positions buttons, but an `all: unset` (or a wrapper) can leave one static: placed while
  // the ripple lives, or it would spread over the nearest positioned ancestor.
  if (getComputedStyle(surface).position === "static") {
    surface.style.position = "relative";
    host.dataset.placed = "";
  }
  surface.append(host);
  return host;
}

function removeHost(host: HTMLElement) {
  if ("placed" in host.dataset) {
    host.parentElement?.style.removeProperty("position");
  }
  host.remove();
}

function start(button: HTMLElement, x: number | null, y: number | null, reduced: boolean): Press {
  const host = hostOf(surfaceOf(button));
  const box = host.getBoundingClientRect();
  const g = rippleGeometry(
    box.width,
    box.height,
    x === null ? null : x - box.left,
    y === null ? null : y - box.top,
    host.classList.contains("free"),
    reduced,
  );
  const dot = button.ownerDocument.createElement("span");
  dot.style.width = dot.style.height = `${g.radius * 2}px`;
  host.append(dot);
  dot.animate(
    [
      { transform: `translate(${g.from.x}px, ${g.from.y}px) scale(${g.from.scale})` },
      { transform: `translate(${g.to.x}px, ${g.to.y}px)` },
    ],
    { duration: GROW_MS, easing: "cubic-bezier(0.2, 0, 0, 1)", fill: "forwards" },
  );
  dot.animate([{ opacity: 0 }, { opacity: 1 }], { duration: FADE_IN_MS, fill: "forwards" });
  return { host, dot, born: performance.now() };
}

function release(press: Press) {
  const wait = Math.max(0, GROW_MS * FADE_AFTER - (performance.now() - press.born));
  setTimeout(() => {
    const fade = press.dot.animate([{ opacity: 1 }, { opacity: 0 }], { duration: FADE_MS, fill: "forwards" });
    fade.onfinish = () => {
      press.dot.remove();
      if (press.host.childElementCount === 0) {
        removeHost(press.host);
      }
    };
  }, wait);
}

function pressable(event: Event): HTMLElement | null {
  const target = event.target;
  if (!(target instanceof Element)) {
    return null;
  }
  const button = target.closest("button");
  return button && !button.disabled && !button.matches(NEVER) ? button : null;
}

const isPressKey = (e: KeyboardEvent) => e.key === " " || e.key === "Enter";

/** Ripples every button of `doc` from then on; returns the uninstall. */
export function installPress(doc: Document): () => void {
  doc.documentElement.toggleAttribute("data-press-sink", PRESS_SINK);
  const motion = typeof matchMedia === "function" ? matchMedia("(prefers-reduced-motion: reduce)") : null;
  const reduced = () => motion?.matches ?? false;
  let keyed: Press[] = [];
  let held: Press[] = [];
  const endHeld = () => {
    held.forEach(release);
    held = [];
  };

  // A press ends on any pointer-up, or when the window loses focus to a native dialog the button
  // opened, which keeps the pointer-up.
  const onPointerDown = (e: PointerEvent) => {
    const button = e.button === 0 ? pressable(e) : null;
    if (button) {
      held.push(start(button, e.clientX, e.clientY, reduced()));
    }
  };
  const onKeyDown = (e: KeyboardEvent) => {
    const button = isPressKey(e) && !e.repeat ? pressable(e) : null;
    if (button) {
      keyed.push(start(button, null, null, reduced()));
    }
  };
  // Released on any press key's keyup: the button may have handed focus on by then.
  const onKeyUp = (e: KeyboardEvent) => {
    if (isPressKey(e)) {
      keyed.forEach(release);
      keyed = [];
    }
  };

  const onBlur = () => {
    endHeld();
    keyed.forEach(release);
    keyed = [];
  };

  const view = doc.defaultView;
  doc.addEventListener("pointerdown", onPointerDown, true);
  doc.addEventListener("pointerup", endHeld, true);
  doc.addEventListener("pointercancel", endHeld, true);
  doc.addEventListener("keydown", onKeyDown, true);
  doc.addEventListener("keyup", onKeyUp, true);
  view?.addEventListener("blur", onBlur);
  return () => {
    doc.removeEventListener("pointerdown", onPointerDown, true);
    doc.removeEventListener("pointerup", endHeld, true);
    doc.removeEventListener("pointercancel", endHeld, true);
    doc.removeEventListener("keydown", onKeyDown, true);
    doc.removeEventListener("keyup", onKeyUp, true);
    view?.removeEventListener("blur", onBlur);
    doc.documentElement.removeAttribute("data-press-sink");
  };
}
