import type { ModelInfo } from "$lib/api";
import { protocolUrl } from "$lib/images";

/** Part of every picture's key: bump it when pictures are drawn differently. */
export const CLAY_VERSION = 1;

/**
 * The disk cache key of a prefab's clay picture: its assembled scene (nested prefabs included)
 * and the content of every model file it places.
 */
export async function clayKey(info: ModelInfo): Promise<string> {
  const models = Object.entries(info.models ?? {})
    .map(([path, m]) => `${path}=${m.key ?? ""}`)
    .sort();
  const text = JSON.stringify({ key: info.key, scene: info.scene, models });
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  const hex = [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
  return `clay|${hex}|${CLAY_VERSION}`;
}

/** Kept pictures share the disk cache the viewers keep parsed meshes in. */
function url(repoId: number, key: string): string {
  return protocolUrl("geometry", new URLSearchParams({ repo: String(repoId), key }));
}

/** The picture kept under `key`, or null. */
export async function keptPicture(repoId: number, key: string): Promise<Blob | null> {
  const r = await fetch(url(repoId, key));
  if (r.ok) {
    return new Blob([await r.arrayBuffer()], { type: "image/png" });
  }
  if (r.status !== 404) {
    console.error(`gitgud: kept clay picture ${key} can't be read: ${r.status} ${await r.text()}`);
  }
  return null;
}

/** Keeps `png` under `key`; a failure is logged, never thrown. */
export async function keepPicture(repoId: number, key: string, png: Blob): Promise<void> {
  try {
    // Bare bytes: a typed body (image/png) makes the webview send a CORS preflight the protocol refuses.
    const r = await fetch(url(repoId, key), { method: "POST", body: await png.arrayBuffer() });
    if (!r.ok) {
      console.error(`gitgud: can't keep clay picture ${key}: ${r.status} ${await r.text()}`);
    }
  } catch (e) {
    console.error(`gitgud: can't keep clay picture ${key}: ${e}`);
  }
}
