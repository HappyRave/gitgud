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

/** A prefab's picture as an object URL, null when it has no mesh to draw; `whole` when no mesh failed to load. */
export interface Picture {
  url: string | null;
  whole: boolean;
}

/** One repo's pictures for the session. Their object URLs are freed as they're replaced, and all on `close`. */
export class RepoPictures {
  readonly #asked = new Map<string, Promise<Picture>>();
  readonly #urls = new Map<string, string>();
  readonly #keys = new Map<string, string>();
  readonly #partial = new Map<string, string>();
  #closed = false;

  /** The picture of `path`, made once with `make`; one drawn without some of its meshes, or failed, is made again. */
  get(path: string, make: () => Promise<Picture>): Promise<Picture> {
    const asked = this.#asked.get(path);
    if (asked) {
      return asked;
    }
    const made = make();
    const forget = () => {
      if (this.#asked.get(path) === made) {
        this.#asked.delete(path);
      }
    };
    this.#asked.set(path, made);
    made.then((p) => !p.whole && forget(), forget);
    return made;
  }

  /** The URL already made for the content `key`, which `path` now has. */
  known(path: string, key: string): string | null {
    const old = this.#keys.get(path);
    this.#keys.set(path, key);
    // A copy of the prefab may still show the old content.
    if (old && old !== key && ![...this.#keys.values()].includes(old)) {
      this.#free(this.#urls, old);
    }
    const url = this.#urls.get(key) ?? null;
    if (url) {
      this.#free(this.#partial, path);
    }
    return url;
  }

  /** Makes `png` the picture of `path`; under the content `key` when it was drawn whole. */
  add(path: string, key: string | null, png: Blob | null): string | null {
    if (this.#closed) {
      return null;
    }
    const url = png?.size ? URL.createObjectURL(png) : null;
    if (key || url) {
      this.#free(this.#partial, path);
    }
    if (url) {
      const [map, at] = key ? [this.#urls, key] : [this.#partial, path];
      this.#free(map, at);
      map.set(at, url);
    }
    return url;
  }

  close() {
    this.#closed = true;
    for (const url of [...this.#urls.values(), ...this.#partial.values()]) {
      URL.revokeObjectURL(url);
    }
  }

  #free(urls: Map<string, string>, at: string) {
    const url = urls.get(at);
    if (url) {
      URL.revokeObjectURL(url);
      urls.delete(at);
    }
  }
}

const byRepo = new Map<number, RepoPictures>();

export function picturesOf(repoId: number): RepoPictures {
  let pictures = byRepo.get(repoId);
  if (!pictures) {
    pictures = new RepoPictures();
    byRepo.set(repoId, pictures);
  }
  return pictures;
}

/** Frees the pictures of a repo that closed. */
export function forgetPictures(repoId: number) {
  byRepo.get(repoId)?.close();
  byRepo.delete(repoId);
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
