/** Which channels a pixel difference is measured on. */
export type Channel = "rgba" | "rgb" | "r" | "g" | "b" | "a";

export interface HeatmapStats {
  changed: number;
  maxDelta: number;
}

/**
 * Paints the difference of two same-sized RGBA images into `out`: changed pixels red to amber
 * by how much (times `gain`), unchanged ones as the after image's dimmed grey.
 */
export function paintHeatmap(
  before: Uint8ClampedArray,
  after: Uint8ClampedArray,
  channel: Channel,
  gain: number,
  out: Uint8ClampedArray,
): HeatmapStats {
  let changed = 0;
  let maxDelta = 0;
  for (let i = 0; i < before.length; i += 4) {
    const dr = Math.abs(before[i] - after[i]);
    const dg = Math.abs(before[i + 1] - after[i + 1]);
    const db = Math.abs(before[i + 2] - after[i + 2]);
    const da = Math.abs(before[i + 3] - after[i + 3]);
    const d =
      channel === "r"
        ? dr
        : channel === "g"
          ? dg
          : channel === "b"
            ? db
            : channel === "a"
              ? da
              : channel === "rgb"
                ? Math.max(dr, dg, db)
                : Math.max(dr, dg, db, da);
    if (d > maxDelta) {
      maxDelta = d;
    }
    if (d > 0) {
      changed++;
      const amp = Math.min(255, d * gain);
      out[i] = 255;
      out[i + 1] = Math.round(amp * 0.55);
      out[i + 2] = Math.max(48, 220 - Math.round(amp * 0.6));
    } else {
      const luma = Math.round((after[i] * 0.299 + after[i + 1] * 0.587 + after[i + 2] * 0.114) * 0.28);
      out[i] = luma;
      out[i + 1] = luma;
      out[i + 2] = luma;
    }
    out[i + 3] = 255;
  }
  return { changed, maxDelta };
}
