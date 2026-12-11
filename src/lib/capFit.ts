import type { Attachment } from "svelte/attachments";
import { fitBox } from "$lib/buttonFit";
import { prefs } from "$lib/prefs.svelte";
import { screenScale } from "$lib/screenScale.svelte";
import { textLine } from "$lib/textLine";

const VARS = ["--fit-h", "--fit-pt", "--fit-pb", "--fit-mb"] as const;

/** A row-height CSS variable and the length its users fall back to, as in `var(--row-h, 24px)` (CSS px). */
export interface RowVar {
  css: string;
  or: number;
}

/** A row-height variable's length at `el`, following the density setting. */
function rowHeight(el: HTMLElement, { css, or }: RowVar): number {
  void prefs.density;
  const value = getComputedStyle(el).getPropertyValue(css).trim();
  if (!value) {
    return or;
  }
  const px = parseFloat(value);
  if (!(px > 0) || !value.endsWith("px")) {
    throw new Error(`${css} is ${value}, not a length in px`);
  }
  return px;
}

/** A border as drawn: whole device pixels, at least one (CSS px). */
function drawnBorder(css: number, scale: number): number {
  return css > 0 ? Math.max(1, Math.floor(css * scale + 1e-6)) / scale : 0;
}

/**
 * For a box with its own CSS (a pill, a chip): draws it `nominal` CSS px tall with its label's
 * capitals on its centre in whole device pixels, as the shared buttons are ($lib/buttonFit), re-fitted
 * when the screen scale changes. Its font and line height are read from the box itself. A `tile` (a
 * list's header, whose fill meets the rows') keeps its height. In a `.seg` the segmented frame closes
 * around a box drawn a pixel short, so it gives no margin back. A box centred in a line `within` CSS px
 * tall (a list row, or a row-height variable read from the box, which density changes) gets a device
 * pixel of top margin when centring would put it half a pixel off, since its frame and its text then
 * round apart.
 */
export function capFit(nominal: number, { tile = false, within }: { tile?: boolean; within?: (() => number) | RowVar } = {}): Attachment<HTMLElement> {
  return (el) => {
    const scale = screenScale.value;
    const style = getComputedStyle(el);
    // A button centres its content itself unless it lays it out as a flex or grid box.
    const centred = /flex|grid/.test(style.display) ? style.alignItems === "center" : el.tagName === "BUTTON";
    const border = drawnBorder(parseFloat(style.borderTopWidth), scale);
    const fit = fitBox(nominal, textLine(el, scale), scale, { centred, border, tile });
    const give = el.parentElement?.classList.contains("seg") ? 0 : fit.marginBottom;
    // The fit's height is the border box's.
    const inside =
      style.boxSizing === "content-box" ? fit.padTop + fit.padBottom + border + drawnBorder(parseFloat(style.borderBottomWidth), scale) : 0;
    const props: [string, number][] = [
      ["height", fit.height - inside],
      ["padding-top", fit.padTop],
      ["padding-bottom", fit.padBottom],
      // Set, not added: a button would otherwise also keep the shared size's pixel from app.css.
      ["margin-bottom", give],
    ];
    if (within) {
      const line = typeof within === "function" ? within() : rowHeight(el, within);
      const spare = Math.round(line * scale) - Math.round((fit.height + give) * scale);
      props.push(["margin-top", spare % 2 ? 1 / scale : 0]);
    }
    for (const [p, v] of props) {
      el.style.setProperty(p, `${v}px`);
    }
    return () => props.forEach(([p]) => el.style.removeProperty(p));
  };
}

/**
 * For a framed group its parent centres off the device grid (a segmented control in a header): moves it
 * onto whole device pixels after layout, so its frame and its fitted labels round together.
 */
export const snapTop: Attachment<HTMLElement> = (el) => {
  const scale = screenScale.value;
  const frame = requestAnimationFrame(() => {
    el.style.removeProperty("top");
    const top = el.getBoundingClientRect().top * scale;
    const nudge = Math.round(top) - top;
    if (Math.abs(nudge) > 0.01) {
      el.style.position = "relative";
      el.style.top = `${nudge / scale}px`;
    }
  });
  return () => {
    cancelAnimationFrame(frame);
    el.style.removeProperty("top");
    el.style.removeProperty("position");
  };
};

/**
 * For a list: fits its rows, as tall as the row-height variable `height` (which the density setting
 * changes) in the list's own font, and hands the fit to them as `--fit-h / -pt / -pb` on the list (rows
 * centre their line and tile, so they keep their height).
 */
export function capFitRows(height: RowVar): Attachment<HTMLElement> {
  return (el) => {
    const scale = screenScale.value;
    const nominal = rowHeight(el, height);
    const fit = fitBox(nominal, textLine(el, scale), scale, { tile: true });
    const values = [fit.height, fit.padTop, fit.padBottom, 0];
    VARS.forEach((v, i) => el.style.setProperty(v, `${values[i]}px`));
    return () => VARS.forEach((v) => el.style.removeProperty(v));
  };
}
