export interface MenuItem {
  label: string;
  hint?: string;
  /** Opens a page in the browser: drawn with the external-link icon. */
  external?: boolean;
  disabled?: boolean;
  /** Why the entry can't run now: greyed, with the reason in its hint's place. */
  why?: string | null;
  /** A setting the entry turns on and off, or one choice of several: drawn with a tick while on. */
  checked?: boolean;
  /** Opens a new group: a line above it. */
  group?: boolean;
  /** Takes something away: drawn in red. */
  danger?: boolean;
  /** A menu of the entry's own, shown in this one's place by a right-click, or a click when there is no `run`. */
  opens?: () => MenuContent;
  run?: () => void;
}

/** A menu's entries, under what they act on. */
export interface MenuContent {
  title?: string;
  detail?: string;
  items: MenuItem[];
}

export interface OpenMenu extends MenuContent {
  x: number;
  y: number;
}

/** Where a `contextmenu` event opens its menu: at the pointer, or under the row for Shift+F10 and the menu key. */
export function menuPosition(event: MouseEvent): { x: number; y: number } {
  if (event.clientX !== 0 || event.clientY !== 0) {
    return { x: event.clientX, y: event.clientY };
  }
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
  return { x: rect.left + 16, y: rect.bottom };
}

/** Where the menu of a clicked button opens: right under it. */
export function menuUnder(event: MouseEvent): { x: number; y: number } {
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
  return { x: rect.left, y: rect.bottom + 2 };
}

/** The groups one after the other, a line between them; empty ones leave no line. */
export function grouped(...groups: MenuItem[][]): MenuItem[] {
  return groups
    .filter((g) => g.length)
    .flatMap((g, i) => (i ? [{ ...g[0], group: true }, ...g.slice(1)] : g));
}
