import type { RefLabel } from "$lib/api";

/** The share of a row's width its message always keeps. */
const MESSAGE_SHARE = 0.4;
/** A character of the labels' mono type, and what a label adds around its text (border, padding, gap). */
const CHAR = 6.4;
const AROUND = 17;
const CHECK = 14;
const MORE = 30;
const MIN_CHARS = 7;

export interface ShownLabel {
  label: RefLabel;
  text: string;
}

export function labelName(label: RefLabel): string {
  return label.kind === "head" ? "HEAD" : label.name;
}

const leads = (l: RefLabel) => l.kind === "head" || (l.kind === "branch" && l.current);

/** `name` in at most `max` characters, cut in the middle: the end is where branch names differ. */
export function midCut(name: string, max: number): string {
  if (name.length <= max) {
    return name;
  }
  const tail = Math.floor((max - 1) * 0.45);
  return `${name.slice(0, max - 1 - tail)}…${name.slice(name.length - tail)}`;
}

/** The labels a row `width` px wide shows beside its message: what you have checked out first, cut
 *  if it must be, then the others whole while they fit. `more` are the ones left out. */
export function fitLabels(labels: RefLabel[], width: number): { shown: ShownLabel[]; more: RefLabel[] } {
  const ordered = [...labels.filter(leads), ...labels.filter((l) => !leads(l))];
  const size = (l: RefLabel, text: string) => text.length * CHAR + AROUND + (l.kind === "branch" && l.current ? CHECK : 0);
  const shown: ShownLabel[] = [];
  let left = width * (1 - MESSAGE_SHARE);
  for (const [i, label] of ordered.entries()) {
    const name = labelName(label);
    const room = left - (i < ordered.length - 1 ? MORE : 0);
    const text = i === 0 ? midCut(name, Math.max(MIN_CHARS, Math.floor((room - size(label, "")) / CHAR))) : name;
    if (i > 0 && size(label, text) > room) {
      break;
    }
    shown.push({ label, text });
    left -= size(label, text);
  }
  return { shown, more: ordered.slice(shown.length) };
}
