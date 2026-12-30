import type { ModelMaterial } from "$lib/api";
import { type ModelCache, modelCache } from "./cache";
import { geometryWorker, type LoadedModel, type LoadSource, loadModel } from "./load";
import { withBase } from "./materials";
import { prefs } from "$lib/prefs.svelte";

export function raceAbort<T>(promise: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) {
    return promise;
  }
  if (signal.aborted) {
    return Promise.reject(signal.reason);
  }
  return new Promise<T>((resolve, reject) => {
    const onAbort = () => reject(signal.reason);
    signal.addEventListener("abort", onAbort, { once: true });
    promise.then(
      (v) => {
        signal.removeEventListener("abort", onAbort);
        resolve(v);
      },
      (e) => {
        signal.removeEventListener("abort", onAbort);
        reject(e);
      },
    );
  });
}

/**
 * Loads a model file through `cache` when the backend named its content
 * (`info.key`), so the same file at the same content is read and parsed once. Loaded whole,
 * it is kept per URL: the textures and buffers it names come from that version.
 * The result is shared: clone what goes into a scene.
 */
export function loadShared(src: LoadSource, cache: ModelCache = modelCache): Promise<LoadedModel> {
  if (!src.info?.key) {
    return loadModel(src);
  }
  const own = src.shareMaterials === false && !geometryWorker(src) ? "|own" : "";
  const key = `${src.kind}${own}|${src.geometryOnly ? "geo" : src.url}|${prefs.textureMax}|${JSON.stringify({ ...src.info, materials: src.info.materials.map(withBase) })}`;
  const promise = cache.model(key, () => loadModel({ ...src, signal: undefined })).then((m) => {
    if (!src.signal?.aborted) {
      src.onProgress?.({ phase: "done" });
    }
    return m;
  });
  return raceAbort(promise, src.signal);
}

/** A key for the material `desc` describes, when every texture it uses is named by content. */
export function materialKey(given: ModelMaterial): string | null {
  const desc = withBase(given);
  if ((desc.baseMap && !desc.baseMapKey) || (desc.normalMap && !desc.normalMapKey)) {
    return null;
  }
  return `mat|${prefs.textureMax}|${JSON.stringify(desc)}`;
}
