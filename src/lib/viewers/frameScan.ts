import { diffSpans, frameDifference, sampleTimes } from "./video";

const SAMPLE_WIDTH = 96;

export interface FrameScan {
  fps: number;
  signal: AbortSignal;
  onprogress: (done: number, total: number) => void;
}

/** Waits for `type` on `video`; rejects on its error or the scan's abort, so a failed seek can't hang. */
function once(video: HTMLVideoElement, type: string, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const settled = new AbortController();
    const on = (target: EventTarget, name: string, settle: () => void) =>
      target.addEventListener(
        name,
        () => {
          settled.abort();
          settle();
        },
        { signal: settled.signal },
      );
    on(video, type, resolve);
    on(video, "error", () => reject(new Error(video.error?.message || "the video can't be read")));
    on(signal, "abort", () => reject(signal.reason));
  });
}

/** A hidden player with its metadata read. */
async function openHidden(video: HTMLVideoElement, url: string, signal: AbortSignal): Promise<number> {
  // The protocol is another origin: without CORS, the drawn frames taint the canvas.
  Object.assign(video, { crossOrigin: "anonymous", src: url, muted: true, preload: "auto" });
  if (video.readyState < 1) {
    await once(video, "loadedmetadata", signal);
  }
  return Number.isFinite(video.duration) ? video.duration : 0;
}

/** Where the frames of two videos differ, as `[start, end]` fractions of the longer one. */
export async function scanFrames(before: string, after: string, { fps, signal, onprogress }: FrameScan): Promise<[number, number][]> {
  const a = document.createElement("video");
  const b = document.createElement("video");
  try {
    const lengths = await Promise.all([openHidden(a, before, signal), openHidden(b, after, signal)]);
    const shorter = Math.min(...lengths);
    if (shorter <= 0) {
      return [];
    }
    const w = SAMPLE_WIDTH;
    const h = Math.max(1, Math.round((w * (b.videoHeight || 9)) / (b.videoWidth || 16)));
    const g = Object.assign(document.createElement("canvas"), { width: w, height: h }).getContext("2d", { willReadFrequently: true });
    if (!g) {
      throw new Error("No 2D canvas to compare frames on");
    }
    const grab = async (v: HTMLVideoElement, t: number) => {
      signal.throwIfAborted();
      if (Math.abs(v.currentTime - t) >= 1e-4 || v.readyState < 2) {
        const seeked = once(v, "seeked", signal);
        v.currentTime = t;
        await seeked;
      }
      g.drawImage(v, 0, 0, w, h);
      return g.getImageData(0, 0, w, h).data;
    };
    const times = sampleTimes(shorter, fps);
    const scores: number[] = [];
    onprogress(0, times.length);
    for (const t of times) {
      scores.push(frameDifference(await grab(a, t), await grab(b, t)));
      onprogress(scores.length, times.length);
    }
    const scale = shorter / Math.max(...lengths);
    return diffSpans(scores).map(([start, end]) => [start * scale, end * scale]);
  } finally {
    // The hidden players hold decoders until their source goes.
    for (const v of [a, b]) {
      v.removeAttribute("src");
      v.load?.();
    }
  }
}
