/**
 * How a repo tab lays out its panes for the window's size (R14-B, Reflow):
 * - `full`: sidebar | history | inspector;
 * - `drawer`: history | inspector, the sidebar opens over them;
 * - `stack`: history over the inspector (a narrow, tall window);
 * - `switch`: one pane at a time, History | Changes (a narrow, short window).
 */
import { FOLD_SLACK } from "./motion";

export type BodyLayout = "full" | "drawer" | "stack" | "switch";

/** Below this width the sidebar becomes a drawer. */
export const DRAWER_BELOW = 760;
/** Below this width history and inspector no longer sit side by side. */
export const NARROW_BELOW = 600;
/** A narrow window at least this tall stacks history over the inspector; a shorter one switches. */
export const STACK_MIN_HEIGHT = 400;
/** Below this height the working copy's diff opens over its lists instead of under them. */
export const FOLD_DIFF_BELOW = 560;
/** A stacked window shorter than this keeps three rows of history and drops the pane's extras. */
export const TIGHT_STACK_BELOW = 560;
/** Below this height the strip floats instead of taking a row. */
export const FLOAT_STRIP_BELOW = 480;

export function bodyLayout(width: number, height: number): BodyLayout {
  if (width >= DRAWER_BELOW) {
    return "full";
  }
  if (width >= NARROW_BELOW) {
    return "drawer";
  }
  return height >= STACK_MIN_HEIGHT ? "stack" : "switch";
}

const RANK: Record<BodyLayout, number> = { full: 0, drawer: 1, stack: 2, switch: 3 };

/**
 * `bodyLayout` with hysteresis (R15): a window folds as soon as it crosses a threshold, and unfolds
 * only once it has FOLD_SLACK px to spare, so holding the edge on a threshold can't flicker.
 */
export function settleLayout(prev: BodyLayout | null, width: number, height: number): BodyLayout {
  const next = bodyLayout(width, height);
  if (!prev || RANK[next] >= RANK[prev]) {
    return next;
  }
  const back = bodyLayout(width - FOLD_SLACK, height - FOLD_SLACK);
  return RANK[back] < RANK[prev] ? back : prev;
}

/** Whether the working copy shows a file's diff over its lists (on a click) rather than in a slot below them. */
export function foldsDiff(layout: BodyLayout, height: number): boolean {
  return layout === "stack" || height < FOLD_DIFF_BELOW;
}
