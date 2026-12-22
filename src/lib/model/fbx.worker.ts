import { failure, refusal } from "$lib/failure";
import { fetchGeometry, keepGeometry } from "./geometryCache";
import { readMeshBundle } from "./meshBundle";
import type { GeometryKind } from "./readGeometry";
import { readScene, type SceneFormat } from "./readScene";

/** Parsed meshes waiting to be kept: sent once the pool is idle, or when buffered bytes reach threshold. */
const MAX_PENDING_ENTRIES = 64;
const FLUSH_ENTRIES = 32;
const FLUSH_BYTES = 64 * 1024 * 1024;
const pending: [string, ArrayBuffer][] = [];
let pendingBytes = 0;
let flushing: Promise<void> | null = null;

function flush(): Promise<void> {
  if (flushing) {
    return flushing;
  }
  flushing = (async () => {
    try {
      for (let next = pending.shift(); next; next = pending.shift()) {
        pendingBytes -= next[1].byteLength;
        await keepGeometry(...next);
      }
    } finally {
      flushing = null;
    }
  })();
  return flushing;
}

function enqueueKeep(cache: string, bytes: ArrayBuffer) {
  pending.push([cache, bytes]);
  pendingBytes += bytes.byteLength;
  while (pending.length > MAX_PENDING_ENTRIES) {
    const dropped = pending.shift();
    if (dropped) {
      pendingBytes -= dropped[1].byteLength;
    }
  }
  if (pending.length >= FLUSH_ENTRIES || pendingBytes >= FLUSH_BYTES) {
    void flush();
  }
}

type Job = {
  id: number;
  url: string;
  kind: GeometryKind | "bundle" | "scene";
  cache?: string;
  scene?: { bytes: ArrayBuffer; format: SceneFormat; refs: string };
};

/**
 * Parses model files off the main thread. For prefabs and scenes: geometry and clips only,
 * fetched here (a scene has hundreds; each response and parse would cost the window). A
 * "bundle" is several of a scene's own meshes in one answer. A "scene" is a whole model file
 * the main thread downloaded, parsed with its materials, skinning and clips. `cache` is where
 * parsed meshes are kept by content (see `fetchGeometry`); `flush` sends the ones parsed so far.
 */
self.onmessage = async (e: MessageEvent<Job | { flush: true }>) => {
  if ("flush" in e.data) {
    await flush();
    self.postMessage({ flushed: true });
    return;
  }
  const { id, url, kind, cache, scene } = e.data;
  try {
    if (scene) {
      const { packed, transfer } = await readScene(scene.bytes, scene.format, scene.refs);
      self.postMessage({ id, scene: packed }, { transfer });
      return;
    }
    if (kind === "bundle") {
      const res = await fetch(url);
      if (!res.ok) {
        throw await refusal(res);
      }
      const { meshes, transfer } = await readMeshBundle(await res.arrayBuffer());
      self.postMessage({ id, meshes }, { transfer });
      return;
    }
    const { packed, transfer } = await fetchGeometry(url, kind as GeometryKind, cache, enqueueKeep);
    self.postMessage({ id, packed }, { transfer });
  } catch (err) {
    const { message, kind } = failure(err);
    self.postMessage({ id, error: { message, kind } });
  }
};
