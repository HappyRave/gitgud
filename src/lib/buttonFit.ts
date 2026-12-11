import { textLine, type TextLine } from "$lib/textLine";

/** How a box of a nominal height is drawn so its label's capitals sit on its centre in whole device pixels (CSS px). */
export interface BoxFit {
  height: number;
  padTop: number;
  padBottom: number;
  /** Gives layout back the pixel a shrunk box drew less, so nothing around it moves. */
  marginBottom: number;
}

/**
 * Fits a box `nominal` CSS px tall around one line of text at device scale `scale`. The box is
 * `nominal` rounded to device pixels, one pixel shorter when that and the capitals' height differ in
 * parity (Max, 2026-12-10: "Shrink 1 px"), so the capitals can sit exactly on its centre. The padding
 * moves the line to where the capitals land there: as the extra on one side when the box centres its
 * line (`centred`, a flex box), else as the top padding under a `border` CSS px wide. A `tile` (a list
 * row, whose fill meets the next row's) keeps its height, its capitals half a pixel high instead.
 */
export function fitBox(nominal: number, line: TextLine, scale: number, { centred = true, border = 0, tile = false } = {}): BoxFit {
  const laid = Math.round(nominal * scale);
  const drawn = tile ? laid : laid - (((laid - line.capRows) % 2) + 2) % 2;
  // Device rows from the box's top to the capitals' top, then to the baseline.
  const capTop = Math.floor((drawn - line.capRows) / 2);
  const baseline = capTop + line.capMid + line.capRows / 2;
  const height = drawn / scale;
  const lineTop = baseline / scale - line.baseline;
  const marginBottom = (laid - drawn) / scale;
  if (!centred) {
    if (lineTop - border < -1e-9) {
      console.error(`fitBox: a ${line.height} px line can't sit in a ${nominal} px box from its top`);
    }
    return { height, padTop: Math.max(0, lineTop - border), padBottom: 0, marginBottom };
  }
  const shift = lineTop - (height - line.height) / 2;
  return { height, padTop: Math.max(0, 2 * shift), padBottom: Math.max(0, -2 * shift), marginBottom };
}

/** The shared boxes app.css sizes from these fits: element and class, nominal height in CSS px, variable prefix. */
const SHARED: [string, string, number, string][] = [
  ["button", "", 24, "--btn"],
  ["button", "sm", 22, "--btn-sm"],
  ["button", "xs", 20, "--btn-xs"],
  ["button", "xxs", 18, "--btn-xxs"],
  ["button", "", 22, "--btn-banner"],
  ["div", "grp", 24, "--grp"],
];

/** Sets each shared box's fit (the button sizes, a banner's buttons, a list's group header) as `<prefix>-h / -pt / -pb / -mb` on the root, for `scale`. */
export function fitButtons(scale: number): void {
  const root = document.documentElement;
  const host = document.createElement("div");
  host.style.cssText = "position:absolute;left:-9999px;top:0;visibility:hidden";
  document.body.append(host);
  for (const [tag, cls, nominal, name] of SHARED) {
    const probe = document.createElement(tag);
    probe.className = cls;
    probe.textContent = "H";
    host.append(probe);
    const fit = fitBox(nominal, textLine(probe, scale), scale);
    root.style.setProperty(`${name}-h`, `${fit.height}px`);
    root.style.setProperty(`${name}-pt`, `${fit.padTop}px`);
    root.style.setProperty(`${name}-pb`, `${fit.padBottom}px`);
    root.style.setProperty(`${name}-mb`, `${fit.marginBottom}px`);
  }
  host.remove();
}
