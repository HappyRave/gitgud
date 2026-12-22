import { pushTo } from "$lib/util";
import { loadMeshBundle } from "./fbxPool";
import { Failure } from "$lib/failure";
import type { LoadedModel } from "./load";
import { unpackFbx } from "./packFbx";

/** Meshes per request: few requests, yet a scene still fills in nearest first. */
const PER_BUNDLE = 32;

/**
 * Loads a scene's own meshes (`fileID`s inside the file at `path`) in bundles: those
 * asked for in the same task go out together, in the order asked, a few dozen per request.
 */
export function inlineBatcher(
  urlFor: (path: string, ids: string[]) => string,
  signal?: AbortSignal,
): (path: string, id: string) => Promise<LoadedModel> {
  let queue: { path: string; id: string; resolve: (m: LoadedModel) => void; reject: (e: Error) => void }[] = [];

  const send = (path: string, batch: typeof queue) => {
    if (signal?.aborted) {
      const err = signal.reason instanceof Error ? signal.reason : new Error(String(signal.reason ?? "aborted"));
      batch.forEach((b) => b.reject(err));
      return;
    }
    loadMeshBundle(
      urlFor(
        path,
        batch.map((b) => b.id),
      ),
      signal,
    ).then(
      (meshes) => {
        const byId = new Map(meshes.map((m) => [m.id, m]));
        for (const b of batch) {
          const m = byId.get(b.id);
          if (m && "packed" in m) {
            b.resolve(unpackFbx(m.packed, 1));
          } else {
            b.reject(new Failure(m?.error ?? `${path} sent nothing for Mesh &${b.id}`));
          }
        }
      },
      (e) => {
        const err = e instanceof Error ? e : new Error(String(e));
        batch.forEach((b) => b.reject(err));
      },
    );
  };

  const flush = () => {
    const all = queue;
    queue = [];
    if (signal?.aborted) {
      const err = signal.reason instanceof Error ? signal.reason : new Error(String(signal.reason ?? "aborted"));
      all.forEach((b) => b.reject(err));
      return;
    }
    const byPath = new Map<string, typeof queue>();
    for (const q of all) {
      pushTo(byPath, q.path, q);
    }
    for (const [path, list] of byPath) {
      for (let i = 0; i < list.length; i += PER_BUNDLE) {
        send(path, list.slice(i, i + PER_BUNDLE));
      }
    }
  };

  return (path, id) => {
    if (signal?.aborted) {
      return Promise.reject(signal.reason instanceof Error ? signal.reason : new Error(String(signal.reason ?? "aborted")));
    }
    return new Promise((resolve, reject) => {
      if (queue.length === 0) {
        setTimeout(flush, 0);
      }
      queue.push({ path, id, resolve, reject });
    });
  };
}
