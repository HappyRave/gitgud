/** A line of text as the screen lays it out, for an element's font and line height at a device scale. */
export interface TextLine {
  /** Height of the line box, CSS pixels (as layout computes it). */
  height: number;
  /** Baseline below the line box's top, CSS pixels. */
  baseline: number;
  /** Height of a capital's ink, device pixels. */
  capRows: number;
  /** Device pixels from the baseline up to the middle of a capital's ink. */
  capMid: number;
}

const cache = new Map<string, TextLine>();

/** Rows a capital "H" inks above its baseline: `above` to its top, `lift` to its bottom (0 on the baseline). */
function capRows(font: string, scale: number): { above: number; lift: number } {
  const size = 96;
  const base = 72;
  const ctx = new OffscreenCanvas(size, size).getContext("2d", { willReadFrequently: true });
  if (!ctx) {
    throw new Error("textLine: no 2D canvas");
  }
  ctx.scale(scale, scale);
  ctx.font = font;
  ctx.fillText("H", 4 / scale, base / scale);
  const data = ctx.getImageData(0, 0, size, size).data;
  let top = -1;
  let bottom = -1;
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      if (data[(y * size + x) * 4 + 3] >= 128) {
        if (top < 0) {
          top = y;
        }
        bottom = y + 1;
        break;
      }
    }
  }
  if (top < 0) {
    throw new Error(`textLine: "${font}" drew nothing`);
  }
  return { above: base - top, lift: base - bottom };
}

/** Lays out one line in `font` / `lineHeight` off screen and reads its box height and baseline. */
function layout(font: string, lineHeight: string): { height: number; baseline: number } {
  const probe = document.createElement("div");
  probe.style.cssText = `position:absolute;left:-9999px;top:0;visibility:hidden;white-space:nowrap;font:${font};line-height:${lineHeight}`;
  const mark = document.createElement("span");
  mark.style.cssText = "display:inline-block;width:0;height:0";
  probe.append("H", mark);
  document.body.append(probe);
  const box = probe.getBoundingClientRect();
  const line = { height: box.height, baseline: mark.getBoundingClientRect().top - box.top };
  probe.remove();
  return line;
}

/** The line `el`'s own text sits on, measured once per font, line height and scale. */
export function textLine(el: Element, scale: number): TextLine {
  const style = getComputedStyle(el);
  const font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
  const key = `${font}|${style.lineHeight}|${scale}`;
  let line = cache.get(key);
  if (!line) {
    const cap = capRows(font, scale);
    line = { ...layout(font, style.lineHeight), capRows: cap.above - cap.lift, capMid: (cap.above + cap.lift) / 2 };
    cache.set(key, line);
  }
  return line;
}
