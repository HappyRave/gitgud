import { call } from "$lib/api/client";
import { prefs, storeTextSize, TEXT_SIZES } from "$lib/prefs.svelte";

/** Draws the interface at the chosen size. WebView2 zooms the page, so icons, rows and canvases follow. */
export async function applyTextSize(): Promise<void> {
  await call("set_text_size", { percent: prefs.textSize }).catch((err) => console.error("text size:", err));
}

export function setTextSize(percent: number): Promise<void> {
  storeTextSize(percent);
  return applyTextSize();
}

/** One size up (1) or down (-1), or back to 100 % (0). */
export function stepTextSize(step: 1 | -1 | 0): Promise<void> {
  const at = TEXT_SIZES.indexOf(prefs.textSize);
  const next = step === 0 ? 100 : TEXT_SIZES[Math.min(TEXT_SIZES.length - 1, Math.max(0, at + step))];
  return next === prefs.textSize ? Promise.resolve() : setTextSize(next);
}
