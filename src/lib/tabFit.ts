export interface TabWidths {
  /** Room shared by the tab row and the hint buttons, in px. */
  room: number;
  /** Hint buttons as words + keys, and as icons + keys. */
  hintsWide: number;
  hintsCompact: number;
  library: number;
  add: number;
  /** The "+N" overflow chip. */
  chip: number;
  gap: number;
  tabs: { key: string; width: number; selected: boolean }[];
}

export interface TabFit {
  compact: boolean;
  /** Keys of the tabs folded into the overflow chip. */
  folded: string[];
}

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
  return level(loose) < level(previous) ? loose : previous;
}

const level = (f: TabFit) => (f.compact ? 1 + f.folded.length : 0);

function fit(w: TabWidths): TabFit {
  const all = row([w.library, ...w.tabs.map((t) => t.width), w.add], w.gap);
  if (all <= w.room - w.hintsWide) {
    return { compact: false, folded: [] };
  }
  if (all <= w.room - w.hintsCompact) {
    return { compact: true, folded: [] };
  }
  const selected = w.tabs.find((t) => t.selected);
  let used = row([w.library, ...(selected ? [selected.width] : []), w.chip, w.add], w.gap);
  const free = w.room - w.hintsCompact;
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
  return { compact: true, folded };
}
