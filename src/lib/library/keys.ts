import { inTextField, opLogKey } from "$lib/keys";

/** What a key press on the Library tab does. */
export type LibraryKeyAction =
  | { kind: "undo" | "redo" }
  | { kind: "select"; id: string }
  | { kind: "open"; path: string }
  | { kind: "remove"; id: string }
  | { kind: "clearQuery" }
  | { kind: "focusFilter" };

export interface LibraryKeyState {
  /** The rows shown, in order. */
  rows: readonly { id: string; path: string; missing: boolean }[];
  selectedId: string | null;
  filterInput: HTMLElement | null;
  query: string;
}

/**
 * The Library's keys: Ctrl+Z / Ctrl+Y undo and redo Library changes, ↑↓ move the selection, Enter
 * opens it, Del removes it, Esc clears the filter, and any other character starts filtering.
 * `null`: not the Library's key. A returned action means the caller prevents the default, except
 * `focusFilter`, whose character must still reach the filter box.
 */
export function libraryKey(event: KeyboardEvent, s: LibraryKeyState): LibraryKeyAction | null {
  const op = opLogKey(event);
  if (op) {
    return { kind: op };
  }
  const target = event.target;
  const inFilter = target === s.filterInput;
  if (inTextField(target) && !inFilter) {
    return null;
  }
  const at = s.rows.findIndex((r) => r.id === s.selectedId);
  if (event.key === "ArrowDown" && s.rows.length > 0) {
    return { kind: "select", id: s.rows[Math.min(s.rows.length - 1, Math.max(0, at) + 1)].id };
  }
  if (event.key === "ArrowUp" && s.rows.length > 0) {
    return { kind: "select", id: s.rows[Math.max(0, at < 0 ? 0 : at - 1)].id };
  }
  const onRow = target instanceof Element && target.matches(".lr");
  if (event.key === "Enter" && (inFilter || onRow || target === document.body)) {
    const row = s.rows[at];
    return row && !row.missing ? { kind: "open", path: row.path } : null;
  }
  if (event.key === "Delete" && !inFilter && s.selectedId) {
    return { kind: "remove", id: s.selectedId };
  }
  if (event.key === "Escape" && s.query) {
    return { kind: "clearQuery" };
  }
  if (!inFilter && !event.ctrlKey && !event.altKey && !event.metaKey && event.key.length === 1 && /\S/.test(event.key)) {
    return { kind: "focusFilter" };
  }
  return null;
}
