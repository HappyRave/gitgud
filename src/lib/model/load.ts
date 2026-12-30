import { type AnimationClip, Group, LoadingManager, type Material, type Mesh, type Object3D } from "three";
import type { SceneFormat } from "./readScene";
import { BitmapTextureLoader } from "./bitmapTexture";
import type { ModelInfo, ModelKind } from "$lib/api";
import { Failure, refusal } from "$lib/failure";
import { type LoadTexture, materialFrom, textureEvents } from "./materials";
import type { Step } from "./progress";
import { Approximations, type BaseSlots } from "./approximations";

export interface LoadedModel {
  root: Object3D;
  clips: AnimationClip[];
  /** Shaders shown through an approximation, by name. */
  approximated: string[];
  /** For each of those shaders, the texture properties its base map can come from. */
  bases?: Record<string, BaseSlots>;
  /** References that couldn't be found ("Cargo › mesh → guid …"). */
  missing: string[];
  /** Gitignored files drawn from the disk copy, the same in every version. */
  fromDisk?: number;
  /** The object each clip animates from (a prefab's Animator), so binding doesn't search the whole scene. */
  clipRoots?: Map<AnimationClip, Object3D>;
}

export interface LoadSource {
  kind: ModelKind;
  /** The model file on the `gitgud` protocol. */
  url: string;
  /** URL of a file the model refers to by name. */
  refUrl: (ref: string) => string;
  /** URL of a repo image by path. */
  imageUrl: (path: string) => string;
  info: ModelInfo | null;
  loadTexture?: LoadTexture;
  /** False when `loadTexture` gives stand-ins: the file's own materials are then kept apart in the cache. */
  shareMaterials?: boolean;
  /** The model file's name, for "Waiting for …". */
  name?: string;
  onProgress?: (step: Step) => void;
  /**
   * Only the meshes, their pivots and the clips (prefabs draw with Unity's materials):
   * an FBX then parses in a worker, without its own materials and textures.
   */
  geometryOnly?: boolean;
  /** With `geometryOnly`, where gitgud keeps the parsed meshes by content (a `/geometry` URL). */
  geometryCache?: string;
  signal?: AbortSignal;
}

/** Fetches `url`, reporting bytes as they arrive (when the response says its size). */
export async function fetchBytes(
  url: string,
  name: string,
  report: (s: Step) => void = () => {},
  signal?: AbortSignal,
): Promise<Uint8Array> {
  report({ phase: "request", name });
  const res = await fetch(url, { signal });
  if (!res.ok) {
    throw await refusal(res);
  }
  const total = Number(res.headers.get("content-length")) || 0;
  if (!res.body) {
    const all = new Uint8Array(await res.arrayBuffer());
    report({ phase: "download", loaded: all.length, total: all.length });
    return all;
  }
  const reader = res.body.getReader();
  const chunks: Uint8Array[] = [];
  let loaded = 0;
  report({ phase: "download", loaded, total });
  for (;;) {
    if (signal?.aborted) {
      await reader.cancel().catch(() => {});
      throw signal.reason;
    }
    const { done, value } = await reader.read();
    if (done) {
      break;
    }
    chunks.push(value);
    loaded += value.length;
    report({ phase: "download", loaded, total });
  }
  const out = new Uint8Array(loaded);
  let at = 0;
  for (const c of chunks) {
    out.set(c, at);
    at += c.length;
  }
  return out;
}

/**
 * A three.js loading manager that sends the files a model names through `/ref`,
 * reports how many have loaded, and can be awaited until they all have.
 */
export class TrackedFiles {
  readonly manager = new LoadingManager();
  private busy = false;
  private waiting: (() => void)[] = [];
  private readonly signal?: AbortSignal;

  constructor(refUrl: ((ref: string) => string) | null, report: (s: Step) => void = () => {}, signal?: AbortSignal) {
    this.signal = signal;
    const m = this.manager;
    m.setURLModifier((u) => (refUrl && !/^(data:|blob:|https?:|gitgud:)/.test(u) ? refUrl(u) : u));
    m.addHandler(/\.(tga|psd|dds|exr|hdr|tiff?)$/i, new BitmapTextureLoader(m, true, signal));
    m.onStart = () => (this.busy = true);
    m.onProgress = (_url, loaded, total) => report({ phase: "files", loaded, total });
    m.onLoad = () => {
      this.busy = false;
      for (const w of this.waiting.splice(0)) {
        w();
      }
    };
  }

  /** Loads a texture through this manager, so it is counted. */
  readonly loadTexture: LoadTexture = (url) =>
    new BitmapTextureLoader(this.manager, true, this.signal).load(url, () =>
      textureEvents.dispatchEvent(new Event("load")),
    );

  idle(): Promise<void> {
    return this.busy ? new Promise((resolve) => this.waiting.push(resolve)) : Promise.resolve();
  }
}

function remap(root: Object3D, src: LoadSource, approximated: Approximations, load: LoadTexture) {
  const info = src.info;
  if (!info) {
    return;
  }
  const made = new Map<number, Material>();
  remapMaterials(root, info.remaps, (ix) => {
    let out = made.get(ix);
    if (!out) {
      const desc = info.materials[ix];
      out = materialFrom(desc, src.imageUrl, load);
      approximated.note(desc);
      made.set(ix, out);
    }
    return out;
  });
}

/** Swaps each mesh's model-file material for the Unity material the import maps its name to. */
export function remapMaterials(root: Object3D, remaps: Record<string, number>, material: (ix: number) => Material) {
  if (Object.keys(remaps).length === 0) {
    return;
  }
  const swap = (m: Material): Material => {
    const ix = remaps[m.name];
    return ix === undefined ? m : material(ix);
  };
  root.traverse((o) => {
    const mesh = o as Mesh;
    if (mesh.isMesh) {
      mesh.material = Array.isArray(mesh.material) ? mesh.material.map(swap) : swap(mesh.material);
    }
  });
}

const SCENE_FORMATS: Partial<Record<ModelKind, SceneFormat>> = { fbx: "fbx", obj: "obj", gltf: "gltf", glb: "glb", asset: "glb" };

/** The worker that parses `src` down to its meshes, without materials; null when it loads whole. */
export const geometryWorker = (src: Pick<LoadSource, "kind" | "geometryOnly">) =>
  !src.geometryOnly ? null : src.kind === "fbx" ? "fbx" : src.kind === "glb" || src.kind === "asset" ? "glb" : null;

/** Loads a standalone model file (FBX, OBJ, glTF, GLB) the way Unity imports it. */
export async function loadModel(src: LoadSource): Promise<LoadedModel> {
  const report = src.onProgress ?? (() => {});
  const approximated = new Approximations();
  const workerKind = geometryWorker(src);
  if (workerKind) {
    // Fetched and parsed in a worker: the main thread only gets the finished buffers.
    report({ phase: "request", name: src.name ?? "model" });
    const [{ loadGeometry }, { unpackFbx }] = await Promise.all([import("./fbxPool"), import("./packFbx")]);
    const model = unpackFbx(
      await loadGeometry(src.url, workerKind, src.geometryCache, src.signal),
      workerKind === "fbx" ? (src.info?.scale ?? 1) : 1,
    );
    report({ phase: "done" });
    return model;
  }
  const format = SCENE_FORMATS[src.kind];
  if (!format) {
    throw new Failure(`${src.kind} files aren't loaded by loadModel`);
  }
  const bytes = await fetchBytes(src.url, src.name ?? "model", report, src.signal);
  const files = new TrackedFiles(src.refUrl, report, src.signal);
  report({ phase: "parse" });
  // Parsed whole in a worker: a big FBX would otherwise freeze the window for seconds.
  const [{ parseScene }, { unpackScene }, { REF_MARK }] = await Promise.all([import("./fbxPool"), import("./packScene"), import("./readScene")]);
  const packed = await parseScene(src.url, bytes.buffer as ArrayBuffer, format, src.refUrl(REF_MARK), src.signal);
  const { root, clips, blobs } = unpackScene(packed, (url, flip) =>
    new BitmapTextureLoader(files.manager, flip, src.signal).load(url, () =>
      textureEvents.dispatchEvent(new Event("load")),
    ),
  );
  try {
    if (format === "fbx") {
      root.scale.multiplyScalar(src.info?.scale ?? 1);
    }
    remap(root, src, approximated, src.loadTexture ?? files.loadTexture);
    await files.idle();
  } catch (err) {
    const { disposeLoadedModel } = await import("./cache");
    disposeLoadedModel({ root, clips, approximated: [], bases: {}, missing: [] });
    throw err;
  } finally {
    for (const url of blobs) {
      URL.revokeObjectURL(url);
    }
  }
  report({ phase: "done" });
  const wrapper = new Group();
  wrapper.name = "(model)";
  wrapper.add(root);
  return { root: wrapper, clips, approximated: approximated.shaders, bases: approximated.bases, missing: [] };
}
