import type { CompositionShare } from "$lib/api";

const SLOTS = ["blue", "orange", "violet", "aqua", "yellow", "pink"] as const;
type Slot = (typeof SLOTS)[number];

/** gitgud's own colours (R23): GitHub's ShaderLab nearly vanishes on the dark panel. */
const LANGUAGES: Record<string, Slot> = {
  "C#": "violet",
  ShaderLab: "aqua",
  HLSL: "yellow",
  Rust: "orange",
  TypeScript: "blue",
  Svelte: "pink",
  Python: "violet",
  "C++": "aqua",
  Go: "yellow",
};

const KINDS: Record<string, Slot> = {
  Textures: "blue",
  Images: "blue",
  Models: "orange",
  Audio: "violet",
  "Scenes and prefabs": "aqua",
  Code: "yellow",
};

const OTHER = "Other";
/** Languages named before the rest become "Other". */
const NAMED = 3;
/** A smaller language, in percent, goes to "Other" too. */
const SMALLEST = 1;

/** One part of a composition bar. */
export interface Slice extends CompositionShare {
  /** 0–100. */
  percent: number;
  /** A CSS colour. */
  color: string;
}

export const sumBytes = (shares: { bytes: number }[]) => shares.reduce((n, s) => n + s.bytes, 0);
export const sumFiles = (shares: CompositionShare[]) => shares.reduce((n, s) => n + s.files, 0);

const colorOf = (slot: Slot | "rest") => `var(--c-${slot})`;

/** The same slot for a name each time, for a language without a colour of its own. */
function anySlot(name: string): Slot {
  let hash = 0;
  for (const c of name) {
    hash = (hash * 31 + c.charCodeAt(0)) >>> 0;
  }
  return SLOTS[hash % SLOTS.length];
}

function slice(share: CompositionShare, total: number, slot: Slot | "rest"): Slice {
  return { ...share, percent: total > 0 ? (share.bytes / total) * 100 : 0, color: colorOf(slot) };
}

/** The biggest languages (`code` is biggest first), then "Other" for the rest when it is more than one. */
export function languageSlices(code: CompositionShare[]): Slice[] {
  const total = sumBytes(code);
  const big = code.filter((s, i) => i === 0 || (i < NAMED && (s.bytes / total) * 100 >= SMALLEST));
  const rest = code.slice(big.length);
  const named = rest.length === 1 ? code : big;
  const used = new Set<Slot>();
  const slices = named.map((share) => {
    const own = LANGUAGES[share.name] ?? anySlot(share.name);
    const from = SLOTS.indexOf(own);
    const slot = SLOTS.map((_, i) => SLOTS[(from + i) % SLOTS.length]).find((s) => !used.has(s)) ?? own;
    used.add(slot);
    return slice(share, total, slot);
  });
  if (rest.length > 1) {
    slices.push(slice({ name: OTHER, bytes: sumBytes(rest), files: sumFiles(rest) }, total, "rest"));
  }
  return slices;
}

/** Every kind of file, biggest first with "Other" last. */
export function kindSlices(kinds: CompositionShare[]): Slice[] {
  const total = sumBytes(kinds);
  const isOther = (s: CompositionShare) => s.name === OTHER;
  return [...kinds.filter((s) => !isOther(s)), ...kinds.filter(isOther)].map((s) => slice(s, total, KINDS[s.name] ?? "rest"));
}

/** "71.3 %", "<0.1 %" for a share too small to round to anything. */
export function percentText(percent: number): string {
  return `${percent > 0 && percent < 0.1 ? "<0.1" : percent.toFixed(1)} %`;
}
