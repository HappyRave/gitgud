import { modelInfo } from "$lib/api";
import { type Failure, failure } from "$lib/failure";
import { type ImageAt, imageUrl, protocolUrl } from "$lib/images";
import { prefs } from "$lib/prefs.svelte";
import { fileName } from "$lib/text";
import type { Object3D } from "three";
import { clone as cloneSkinned } from "three/examples/jsm/utils/SkeletonUtils.js";
import { loadShared } from "./shared";
import type { LoadedModel } from "./load";
import { buildPrefab } from "./prefab";
import { previewTexture } from "./previewTexture";
import { sceneInfo } from "./sceneInfo";
import { LoadProgress } from "./progress";
import { meshFileKind, modelUrl, refUrl, toVersion } from "./source";

/** One version of a model, as the viewer is given it. */
export interface ModelSide {
  label: string;
  at: ImageAt;
  /** The file this side shows, when it isn't the viewer's own path (two files compared). */
  path?: string;
}

/**
 * A loaded side, or why it couldn't load. A scene's `model` can show before its
 * meshes are in; `load` brings them and settles with the same model once it has.
 */
export type Opened =
  | { model: LoadedModel; error: null; load?: () => Promise<LoadedModel> }
  | { model: null; error: Failure; load?: undefined };

/**
 * Loads `path` at `side`'s version with its Unity materials, reporting each
 * file's progress under `side.label`; never throws.
 */
export async function openSide(
  repoId: number,
  path: string,
  side: ModelSide,
  bust: number,
  progress: LoadProgress = new LoadProgress(),
  onPiece?: (obj: Object3D) => void,
  signal?: AbortSignal,
): Promise<Opened> {
  const kind = meshFileKind(path);
  if (!kind) {
    return { model: null, error: failure(`${path} is not a 3D model`) };
  }
  const key = (what: string) => `${side.label}:${what}`;
  try {
    const version = toVersion(side.at);
    progress.report(key("info"), { phase: "info" });
    const info = await sceneInfo(repoId, path, version, bust);
    progress.report(key("info"), { phase: "done" });
    if (info.scene) {
      const model = buildPrefab(info.scene, info.materials, {
        modelUrl: (p) => modelUrl(repoId, p, side.at, bust),
        meshesUrl: (p, ids) => `${modelUrl(repoId, p, side.at, bust)}&meshes=${ids.map(encodeURIComponent).join(",")}`,
        refUrl: (near) => (ref) => previewTexture(refUrl(repoId, near, ref, side.at, bust)),
        imageUrl: (p) => previewTexture(imageUrl(repoId, p, side.at, bust)),
        // The scene's info carries its model files' infos; asking stays for anything it lacks.
        info: (p) => (info.models?.[p] ? Promise.resolve(info.models[p]) : modelInfo(repoId, p, version)),
        geometryUrl: (key) => protocolUrl("geometry", new URLSearchParams({ repo: String(repoId), key })),
        terrainUrl: (p) => `${modelUrl(repoId, p, side.at, bust)}&terrain=1&max=${prefs.textureMax}`,
        progress: (p) => progress.reporter(key(p)),
        onPiece,
        signal,
      });
      model.fromDisk = info.fromDisk;
      return { model, error: null, load: model.load };
    }
    const shared = await loadShared({
      kind,
      url: modelUrl(repoId, path, side.at, bust),
      // The model's own loader reads these references (FBX and glTF images): no DDS.
      refUrl: (ref) => previewTexture(refUrl(repoId, path, ref, side.at, bust), false),
      imageUrl: (p) => previewTexture(imageUrl(repoId, p, side.at, bust)),
      info,
      name: fileName(path),
      onProgress: progress.reporter(key(path)),
      signal,
    });
    if (signal?.aborted) {
      if (!info.key) {
        const { disposeLoadedModel } = await import("./cache");
        disposeLoadedModel(shared);
      }
      throw signal.reason ?? new DOMException("Aborted", "AbortError");
    }
    return { model: { ...shared, root: cloneSkinned(shared.root), fromDisk: info.fromDisk }, error: null };
  } catch (e) {
    progress.report(key(path), { phase: "done" });
    progress.report(key("info"), { phase: "done" });
    return { model: null, error: failure(e) };
  }
}
