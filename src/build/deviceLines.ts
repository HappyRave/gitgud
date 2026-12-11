// PostCSS plugin: every line height and literal box size is rounded to whole device pixels (`--dpx`, set
// by $lib/screenScale), so boxes, line boxes, and the text and icons placed on them, stay on the pixel
// grid at every screen scale.
// Each declaration that sets a line height also sets `--lh`, which app.css's `:where(*)` rule rounds for
// the elements below that set none. `--lh` inherits as written, so an em value follows each element's own
// font as a plain line-height ratio would; `normal` (a `font:` shorthand without a line height) makes the
// rule invalid below it, so those elements inherit `normal` as before.

export const ROUNDED = "round(nearest, var(--lh), var(--dpx, 1px))";

const KEYWORDS = new Set(["inherit", "initial", "unset", "revert", "revert-layer"]);

/** `--lh`'s value for a line height as written: a plain number becomes that many em. */
function lhValue(lineHeight: string): string {
  return /^[\d.]+$/.test(lineHeight) ? `${lineHeight}em` : lineHeight;
}

function rounded(lineHeight: string): [string, string][] {
  if (lineHeight === "normal") {
    return [["--lh", "normal"]];
  }
  return [
    ["--lh", lhValue(lineHeight)],
    ["line-height", ROUNDED],
  ];
}

/**
 * The declarations that replace `prop: value`, or null to keep it as is.
 * `font: 600 12px/18px x` → `font: 600 12px x; --lh: 18px; line-height: <rounded>`;
 * `font: 12px x` → itself plus `--lh: normal`; `line-height: 1.4` → `--lh: 1.4em; line-height: <rounded>`;
 * `all: unset` → itself plus `--lh: normal`, since `all` leaves custom properties alone and a `--lh` from
 * a rule it meant to undo (the base button's) would reach the children while the box inherits its own.
 */
export function rewrite(prop: string, value: string): [string, string][] | null {
  const v = value.trim();
  if (prop === "all") {
    return [["all", v], ...rounded("normal")];
  }
  if (KEYWORDS.has(v) || v.includes("round(")) {
    return null;
  }
  if (prop === "line-height") {
    return v === "normal" ? [["line-height", v], ...rounded(v)] : rounded(v);
  }
  if (prop !== "font" || /^(caption|icon|menu|message-box|small-caption|status-bar)$/.test(v)) {
    return null;
  }
  // The line height follows the size's slash: a number, a length or a var() (which may hold commas).
  const m = /^(.*?\d(?:[\w.%]*))\s*\/\s*(var\([^)]*\)|[^\s]+)\s+(.*)$/.exec(v);
  if (!m) {
    return [["font", v], ...rounded("normal")];
  }
  return [["font", `${m[1]} ${m[3]}`], ...rounded(m[2])];
}

const BOX = /^(width|height|(min|max)-(width|height)|top|right|bottom|left|inset(-(block|inline)(-(start|end))?)?|(padding|margin)(-(top|right|bottom|left|block|inline)(-(start|end))?)?|gap|row-gap|column-gap|flex-basis)$/;

/** Splits a value at its top-level spaces, keeping parenthesised groups whole. */
function tokens(value: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let cur = "";
  for (const ch of value) {
    depth += ch === "(" ? 1 : ch === ")" ? -1 : 0;
    if (/\s/.test(ch) && depth === 0) {
      if (cur) {
        out.push(cur);
      }
      cur = "";
    } else {
      cur += ch;
    }
  }
  if (cur) {
    out.push(cur);
  }
  return out;
}

/**
 * A box length in whole device pixels: each literal px size of a box property (height, padding, gap,
 * insets, ...) rounded to `--dpx`, so boxes stack on the pixel grid at 125 % and 175 % too. A calc()
 * of px sizes alone is rounded whole; percentages, var() and keywords are left as they are, since
 * they can resolve to things round() refuses.
 */
export function rewriteBox(prop: string, value: string): string | null {
  if (!BOX.test(prop) || value.includes("round(")) {
    return null;
  }
  let changed = false;
  const out = tokens(value.trim()).map((t) => {
    const plain = /^-?[\d.]+px$/.test(t) && parseFloat(t) !== 0;
    const calc = /^calc\(/.test(t) && !/%|var\(|[a-z]+\(/.test(t.slice(5)) && /px/.test(t);
    if (!plain && !calc) {
      return t;
    }
    changed = true;
    return `round(nearest, ${t}, var(--dpx, 1px))`;
  });
  return changed ? out.join(" ") : null;
}

interface Decl {
  prop: string;
  value: string;
  cloneBefore(over: { prop: string; value: string }): unknown;
  remove(): void;
}

interface Root {
  walkDecls(each: (decl: Decl) => void): void;
}

export function deviceLines() {
  return {
    postcssPlugin: "device-lines",
    // One pass over the declarations as written: a visitor would see its own output again.
    Once(root: Root) {
      const decls: Decl[] = [];
      root.walkDecls((d) => decls.push(d));
      for (const decl of decls) {
        const box = rewriteBox(decl.prop, decl.value);
        if (box) {
          decl.value = box;
          continue;
        }
        const out = rewrite(decl.prop, decl.value);
        if (!out) {
          continue;
        }
        for (const [prop, value] of out) {
          decl.cloneBefore({ prop, value });
        }
        decl.remove();
      }
    },
  };
}
deviceLines.postcss = true;
