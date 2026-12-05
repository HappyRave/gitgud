import { Box3, type Material, type Mesh, type Object3D, PerspectiveCamera, Scene, Sphere, Texture, WebGLRenderer } from "three";
import { type ModelInfo, modelInfo } from "$lib/api";
import { clayKey, keepPicture, keptPicture } from "./clayCache";
import { imageUrl, protocolUrl } from "$lib/images";
import { ShadingKit } from "$lib/model/materials";
import { assemblePrefab } from "$lib/model/prefab";
import { modelUrl, refUrl } from "$lib/model/source";
import { FOV, framingCamera } from "$lib/model/view";

/** A card picture's size in CSS pixels; drawn at twice that. */
export const CLAY_W = 96;
export const CLAY_H = 72;

const WORKTREE = { at: "worktree" } as const;
/** Prefabs drawn in clay never ask for a texture. */
const BLANK = new Texture();

let renderer: WebGLRenderer | null = null;
let kit: ShadingKit | null = null;
/** One picture at a time: they share the renderer, and each parses its meshes in the worker pool. */
let queue: Promise<unknown> = Promise.resolve();
const pictures = new Map<string, Promise<string | null>>();

/**
 * Prefab `path` of repo `repoId` in clay, as an object URL; null when it has no mesh to draw.
 * Kept for the session, and on disk once drawn whole. Downloads nothing: meshes whose LFS
 * objects aren't here are left out.
 */
export function clayPicture(repoId: number, path: string, signal?: AbortSignal): Promise<string | null> {
  const key = `${repoId}|${path}`;
  let p = pictures.get(key);
  if (!p) {
    p = picture(repoId, path, signal);
    pictures.set(key, p);
    // An abandoned or failed one is drawn again when asked again.
    p.catch(() => pictures.delete(key));
  }
  return p;
}

async function picture(repoId: number, path: string, signal?: AbortSignal): Promise<string | null> {
  const info = await modelInfo(repoId, path, "worktree", false);
  if (!info.scene) {
    return null;
  }
  const key = await clayKey(info);
  const kept = await keptPicture(repoId, key);
  if (kept) {
    // Kept empty: the prefab has no mesh to draw.
    return kept.size ? URL.createObjectURL(kept) : null;
  }
  const drawn = queue.then(() => (signal?.aborted ? Promise.reject(signal.reason) : draw(repoId, path, info, signal)));
  queue = drawn.catch(() => {});
  const { png, whole } = await drawn;
  // A picture with meshes not downloaded yet is drawn again once they are.
  if (whole) {
    void keepPicture(repoId, key, png ?? new Blob());
  }
  return png ? URL.createObjectURL(png) : null;
}

/** The picture, null when there's no mesh to draw; `whole` when no mesh failed to load. */
async function draw(repoId: number, path: string, info: ModelInfo, signal?: AbortSignal): Promise<{ png: Blob | null; whole: boolean }> {
  const prefab = info.scene!;
  const local = (p: string) => `${modelUrl(repoId, p, WORKTREE)}&fetch=0`;
  const model = await assemblePrefab(prefab, info.materials, {
    modelUrl: local,
    meshesUrl: (p, ids) => `${local(p)}&meshes=${ids.map(encodeURIComponent).join(",")}`,
    refUrl: (near) => (ref) => refUrl(repoId, near, ref, WORKTREE),
    imageUrl: (p) => imageUrl(repoId, p, WORKTREE),
    info: (p) => (info.models?.[p] ? Promise.resolve(info.models[p]) : modelInfo(repoId, p, "worktree", false)),
    geometryUrl: (key) => protocolUrl("geometry", new URLSearchParams({ repo: String(repoId), key })),
    terrainUrl: (p) => `${local(p)}&terrain=1&max=256`,
    loadTexture: () => BLANK,
    signal,
  });
  renderer ??= new WebGLRenderer({ canvas: document.createElement("canvas"), antialias: true, alpha: true });
  kit ??= new ShadingKit();
  const clay = kit.clay("same");
  const owned: { dispose(): void }[] = [];
  const boxes: Object3D[] = [];
  let meshes = 0;
  model.root.traverse((o) => {
    // A mesh that couldn't load stands in as a wire box; the picture leaves it out.
    if (o.userData.missing) {
      boxes.push(o);
      return;
    }
    const mesh = o as Mesh;
    if (!mesh.isMesh) {
      return;
    }
    meshes++;
    if (!mesh.geometry.userData.shared) {
      owned.push(mesh.geometry);
    }
    for (const m of [mesh.material].flat() as Material[]) {
      if (!m.userData.shared) {
        owned.push(m);
      }
    }
    mesh.material = clay;
  });
  for (const box of boxes) {
    box.removeFromParent();
  }
  const whole = model.missing.length === prefab.missing.length;
  try {
    if (!meshes) {
      return { png: null, whole };
    }
    const scene = new Scene().add(model.root);
    model.root.updateMatrixWorld(true);
    const sphere = new Box3().setFromObject(model.root).getBoundingSphere(new Sphere());
    const aspect = CLAY_W / CLAY_H;
    const camera = new PerspectiveCamera(FOV, aspect, sphere.radius / 100, sphere.radius * 100);
    camera.position.copy(framingCamera(sphere, aspect));
    camera.lookAt(sphere.center);
    renderer.setPixelRatio(2);
    renderer.setSize(CLAY_W, CLAY_H, false);
    renderer.setClearColor(0, 0);
    renderer.render(scene, camera);
    const png = await new Promise<Blob | null>((done) => renderer!.domElement.toBlob(done, "image/png"));
    if (!png) {
      throw new Error(`clay picture of ${path}: the canvas gave no image`);
    }
    return { png, whole };
  } finally {
    for (const d of owned) {
      d.dispose();
    }
  }
}
