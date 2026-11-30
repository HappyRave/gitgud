/**
 * Stops WebView2's own browser menu (Back, Refresh, Print, Inspect…) everywhere but text
 * fields, where its Cut / Copy / Paste is useful. gitgud's own menus run before this.
 * Returns the selected text when nothing else took the right-click, for a Copy menu.
 */
export function blockBrowserMenu(event: MouseEvent): string | null {
  const target = event.target;
  if (target instanceof HTMLElement && target.closest("input, textarea, [contenteditable]:not([contenteditable='false'])")) {
    return null;
  }
  const handled = event.defaultPrevented;
  event.preventDefault();
  if (handled) {
    return null;
  }
  const text = window.getSelection()?.toString() ?? "";
  return text.trim() ? text : null;
}
