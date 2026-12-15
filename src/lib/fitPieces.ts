import type { Attachment } from "svelte/attachments";
import { FOLD_SLACK } from "./motion";

/**
 * How wide the line wants to be: each child at its own width, whatever it is squeezed to now.
 * A spacer (it grows) counts for nothing, nor does a child on its way out (`--gone` in the CSS).
 */
function wanted(line: HTMLElement): number {
  const style = getComputedStyle(line);
  const px = (v: string) => Number.parseFloat(v) || 0;
  const shown = [...line.children].map((c) => ({ width: c.scrollWidth, style: getComputedStyle(c) })).filter((c) => c.style.display !== "none");
  return (
    px(style.paddingLeft) +
    px(style.paddingRight) +
    px(style.columnGap) * Math.max(0, shown.length - 1) +
    shown.reduce((sum, c) => sum + (px(c.style.flexGrow) > 0 || c.style.getPropertyValue("--gone") ? 0 : c.width), 0)
  );
}

/**
 * Leaves pieces out of a line, one step at a time, until the rest fits its parent less `margin`.
 * `data-fit` lists the steps taken ("1 2"); the line's CSS hides what each one names.
 */
export function fitPieces(steps: number, margin = 0): Attachment<HTMLElement> {
  return (line) => {
    const box = line.parentElement!;
    let taken = 0;
    const fit = () => {
      const room = box.clientWidth - margin;
      const before = taken;
      for (taken = 0; ; taken++) {
        line.dataset.fit = Array.from({ length: taken }, (_, i) => i + 1).join(" ");
        if (taken === steps || wanted(line) + (taken < before ? FOLD_SLACK : 0) <= room) {
          return;
        }
      }
    };
    const resized = new ResizeObserver(fit);
    resized.observe(box);
    const changed = new MutationObserver(fit);
    changed.observe(line, { childList: true, subtree: true, characterData: true });
    fit();
    return () => {
      resized.disconnect();
      changed.disconnect();
    };
  };
}
