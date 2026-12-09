import type { Progress } from "$lib/api";
import { formatBytes } from "$lib/text";

/** "45 s left", "3 min left", "1 h 20 min left". */
export function formatEta(secs: number): string {
  if (secs < 60) {
    return `${Math.max(1, Math.round(secs))} s left`;
  }
  const mins = Math.round(secs / 60);
  if (mins < 60) {
    return `${mins} min left`;
  }
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return m === 0 ? `${h} h left` : `${h} h ${m} min left`;
}

/**
 * The line for a running fetch, pull or push: `verb` is "Pulling" etc. Without `percent` the
 * counted form leaves the percentage out, for a place that shows it in its own column.
 */
export function taskText(verb: string, progress: Progress | null, percent = true): string {
  if (!progress) {
    return `${verb}…`;
  }
  const parts = [`${verb} · ${progress.phase}`];
  const bytes = progress.bytes;
  if (bytes) {
    parts.push(bytes.total > 0 ? `${formatBytes(bytes.done)} / ${formatBytes(bytes.total)}` : formatBytes(bytes.done));
    if (progress.total > 0) {
      parts.push(`${progress.done} / ${progress.total} files`);
    }
    if (bytes.perSec > 0) {
      parts.push(`${formatBytes(bytes.perSec)}/s`);
    }
    if (bytes.etaSecs !== null && bytes.etaSecs > 0 && bytes.total > 0) {
      parts.push(formatEta(bytes.etaSecs));
    }
    return parts.join(" · ");
  }
  if (progress.total > 0) {
    return percent
      ? `${parts[0]} ${progress.percent}% (${progress.done} / ${progress.total})`
      : `${parts[0]} (${progress.done} / ${progress.total})`;
  }
  return `${parts[0]}…`;
}

/**
 * How full the bar is, 0–1, or `null` (the bar sweeps) for a step with nothing to count, or
 * nothing counted yet: `Receiving objects: 0% (0/1234)` would otherwise be an empty bar.
 */
export function taskFraction(progress: Progress | null): number | null {
  if (!progress) {
    return null;
  }
  const counted = progress.total > 0 || (progress.bytes?.total ?? 0) > 0;
  return counted && progress.percent > 0 ? progress.percent / 100 : null;
}
