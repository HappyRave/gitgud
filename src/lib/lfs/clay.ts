import { Box3, type Material, type Mesh, PerspectiveCamera, Scene, Sphere, Texture, WebGLRenderer } from "three";
import { modelInfo } from "$lib/api";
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
 * Kept for the session. The caller must only ask for prefabs whose meshes are on disk: model
 * files are served with LFS's small-file auto-fetch, which would download them.
 */
export function clayPicture(repoId: number, path: string, signal?: AbortSignal): Promise<string | null> {
  const key = `${repoId}|${path}`;
  let p = pictures.get(key);
  if (!p) {
    p = queue.then(() => (signal?.aborted ? Promise.reject(signal.reason) : draw(repoId, path, signal)));
    queue = p.catch(() => {});
    pictures.set(key, p);
    // An abandoned or failed one is drawn again when asked again.
    p.catch(() => pictures.delete(key));
  }
  return p;
}

async function draw(repoId: number, path: string, signal?: AbortSignal): Promise<string | null> {
  const info = await modelInfo(repoId, path, "worktree");
  if (!info.scene) {
    return null;
  }
  const model = await assemblePrefab(info.scene, info.materials, {
    modelUrl: (p) => modelUrl(repoId, p, WORKTREE),
    meshesUrl: (p, ids) => `${modelUrl(repoId, p, WORKTREE)}&meshes=${ids.map(encodeURIComponent).join(",")}`,
    refUrl: (near) => (ref) => refUrl(repoId, near, ref, WORKTREE),
    imageUrl: (p) => imageUrl(repoId, p, WORKTREE),
    info: (p) => (info.models?.[p] ? Promise.resolve(info.models[p]) : modelInfo(repoId, p, "worktree")),
    geometryUrl: (key) => protocolUrl("geometry", new URLSearchParams({ repo: String(repoId), key })),
    terrainUrl: (p) => `${modelUrl(repoId, p, WORKTREE)}&terrain=1&max=256`,
    loadTexture: () => BLANK,
    signal,
  });
  renderer ??= new WebGLRenderer({ canvas: document.createElement("canvas"), antialias: true, alpha: true });
  kit ??= new ShadingKit();
  const clay = kit.clay("same");
  const owned: { dispose(): void }[] = [];
  let meshes = 0;
  model.root.traverse((o) => {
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
  try {
    if (!meshes) {
      return null;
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
    const blob = await new Promise<Blob | null>((done) => renderer!.domElement.toBlob(done, "image/png"));
    if (!blob) {
      throw new Error(`clay picture of ${path}: the canvas gave no image`);
    }
    return URL.createObjectURL(blob);
  } finally {
    for (const d of owned) {
      d.dispose();
    }
  }
}
