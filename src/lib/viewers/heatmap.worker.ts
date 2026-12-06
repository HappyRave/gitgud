import { type Channel, paintHeatmap } from "./heatmap";

/** A new image pair: read once, kept for the channel and gain changes that follow. */
export interface PairMessage {
  pair: number;
  before: ImageBitmap;
  after: ImageBitmap;
  w: number;
  h: number;
}

/** Paint the kept pair's heatmap. */
export interface PaintMessage {
  id: number;
  pair: number;
  channel: Channel;
  gain: number;
}

let kept: { pair: number; w: number; h: number; before: Uint8ClampedArray; after: Uint8ClampedArray } | null = null;
/** Why the newest pair couldn't be read, for each paint of it. */
let failed: { pair: number; error: string } | null = null;

function pixels(image: ImageBitmap, w: number, h: number): Uint8ClampedArray {
  const ctx = new OffscreenCanvas(w, h).getContext("2d", { willReadFrequently: true });
  if (!ctx) {
    throw new Error("No 2D canvas to read pixels on");
  }
  ctx.drawImage(image, 0, 0);
  return ctx.getImageData(0, 0, w, h).data;
}

self.onmessage = (e: MessageEvent<PairMessage | PaintMessage>) => {
  const m = e.data;
  if ("before" in m) {
    kept = null;
    failed = null;
    try {
      kept = { pair: m.pair, w: m.w, h: m.h, before: pixels(m.before, m.w, m.h), after: pixels(m.after, m.w, m.h) };
    } catch (err) {
      failed = { pair: m.pair, error: err instanceof Error ? err.message : String(err) };
    } finally {
      m.before.close();
      m.after.close();
    }
    return;
  }
  if (failed?.pair === m.pair) {
    self.postMessage({ id: m.id, error: failed.error });
    return;
  }
  if (kept?.pair !== m.pair) {
    // A paint of a pair already replaced: the newer one answers.
    self.postMessage({ id: m.id, stale: true });
    return;
  }
  const canvas = new OffscreenCanvas(kept.w, kept.h);
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    self.postMessage({ id: m.id, error: "No 2D canvas to paint the difference on" });
    return;
  }
  const out = ctx.createImageData(kept.w, kept.h);
  const stats = paintHeatmap(kept.before, kept.after, m.channel, m.gain, out.data);
  ctx.putImageData(out, 0, 0);
  const bitmap = canvas.transferToImageBitmap();
  self.postMessage({ id: m.id, bitmap, ...stats }, { transfer: [bitmap] });
};
