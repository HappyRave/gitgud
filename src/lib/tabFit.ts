export interface TabWidths {
  /** Room shared by the tab row and the hint buttons, in px. */
  room: number;
  /** Hint buttons as words + keys, and as icons + keys. */
  hintsWide: number;
  hintsCompact: number;
  library: number;
  add: number;
  /** The "+N" overflow chip, with its chevron. */
  chip: number;
  gap: number;
  /** Tabs at their natural width (the selected one with its × and whole name). */
  tabs: { key: string; width: number; selected: boolean }[];
  /** What the shed steps give back (R16): the selected tab's ×, the chip's chevron, the selected tab's whole name. */
  close?: number;
  chevron?: number;
  name?: number;
}

export interface TabFit {
  compact: boolean;
  /** Keys of the tabs folded into the overflow chip. */
  folded: string[];
  /** The hints give their room up too: even alone, the selected tab didn't fit beside them (R14). */
  hidden?: true;
  /** R16: still too tight, pieces go: 1 New tab, 2 also the selected tab's ×, 3 also the chip's chevron. */
  shed?: 1 | 2 | 3;
  /** R16, last: the selected tab's name is cut to this many px (it ends in …). */
  nameMax?: number;
}

/** The fewest px a cut name keeps: about six letters. */
export const MIN_NAME = 44;

/** Room a tab needs beyond its own width before it unfolds, so a window edge held on a threshold can't flicker. */
export const UNFOLD_SLACK = 24;

const row = (widths: number[], gap: number) => widths.reduce((sum, w) => sum + w, 0) + gap * Math.max(0, widths.length - 1);

/**
 * Tabs are never shrunk: while all fit, the hints show their words; then the hints turn to icons;
 * then the last tabs fold into the chip. The selected tab always stays. Given the fit shown before a
 * resize, a step back (fewer folded, then words again) waits for UNFOLD_SLACK px to spare.
 */
export function fitTabs(w: TabWidths, previous?: TabFit): TabFit {
  const next = fit(w);
  if (!previous || level(next) >= level(previous)) {
    return next;
  }
  const loose = fit({ ...w, room: w.room - UNFOLD_SLACK });
  if (level(loose) < level(previous)) {
    return loose;
  }
  // Held at the cut name: it still follows the room, up to the whole name.
  return previous.nameMax === undefined ? previous : { ...previous, nameMax: nameFor(w) };
}

const level = (f: TabFit) => (f.compact ? 1 + f.folded.length : 0) + (f.hidden ? 1 : 0) + (f.shed ?? 0) + (f.nameMax === undefined ? 0 : 1);

const selectedOf = (w: TabWidths) => w.tabs.find((t) => t.selected);
const hasChip = (w: TabWidths) => w.tabs.length > (selectedOf(w) ? 1 : 0);

/** The tab row with every other tab folded, after `shed` steps. */
function shedRow(w: TabWidths, shed: number): number {
  const selected = selectedOf(w);
  return row(
    [
      w.library,
      ...(selected ? [selected.width - (shed >= 2 ? (w.close ?? 0) : 0)] : []),
      ...(hasChip(w) ? [w.chip - (shed >= 3 ? (w.chevron ?? 0) : 0)] : []),
      ...(shed >= 1 ? [] : [w.add]),
    ],
    w.gap,
  );
}

function nameFor(w: TabWidths): number {
  const name = w.name ?? 0;
  return Math.round(Math.min(name, Math.max(Math.min(name, MIN_NAME), name - (shedRow(w, 3) - w.room))));
}

function fit(w: TabWidths): TabFit {
  const all = row([w.library, ...w.tabs.map((t) => t.width), w.add], w.gap);
  if (all <= w.room - w.hintsWide) {
    return { compact: false, folded: [] };
  }
  if (all <= w.room - w.hintsCompact) {
    return { compact: true, folded: [] };
  }
  const selected = selectedOf(w);
  const least = row([w.library, ...(selected ? [selected.width] : []), ...(w.tabs.length > (selected ? 1 : 0) ? [w.chip] : []), w.add], w.gap);
  if (least > w.room - w.hintsCompact) {
    if (all <= w.room) {
      return { compact: true, folded: [], hidden: true };
    }
    const folded = fold(w, w.room);
    if (least <= w.room) {
      return { compact: true, folded, hidden: true };
    }
    for (const shed of [1, 2, 3] as const) {
      if (shedRow(w, shed) <= w.room) {
        return { compact: true, folded, hidden: true, shed };
      }
    }
    return { compact: true, folded, hidden: true, shed: 3, nameMax: nameFor(w) };
  }
  return { compact: true, folded: fold(w, w.room - w.hintsCompact) };
}

/** The tabs folded to fit `free` px, from the first that doesn't fit on. */
function fold(w: TabWidths, free: number): string[] {
  const selected = w.tabs.find((t) => t.selected);
  let used = row([w.library, ...(selected ? [selected.width] : []), w.chip, w.add], w.gap);
  const folded: string[] = [];
  for (const t of w.tabs) {
    if (t.selected) {
      continue;
    }
    if (folded.length === 0 && used + w.gap + t.width <= free) {
      used += w.gap + t.width;
    } else {
      folded.push(t.key);
    }
  }
  return folded;
}
