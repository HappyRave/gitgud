import type { Material, Mesh, Object3D, Texture, WebGLRenderer } from "three";
import { type ModelInfo, modelInfo } from "$lib/api";
import { clayKey, keepPicture, keptPicture, type Picture, picturesOf, type RepoPictures } from "./clayCache";
import { imageUrl, protocolUrl } from "$lib/images";
import type { ShadingKit } from "$lib/model/materials";
import { assemblePrefab } from "$lib/model/prefab";
import { modelUrl, refUrl } from "$lib/model/source";
import { FOV, framingCamera } from "$lib/model/runtime";
import { raceAbort } from "$lib/model/shared";

/** A card picture's size in CSS pixels; drawn at twice that. */
export const CLAY_W = 96;
export const CLAY_H = 72;

const WORKTREE = { at: "worktree" } as const;
const IDLE_DISPOSE_MS = 30_000;

let threeMod: Promise<typeof import("three")> | null = null;
const loadThree = () => (threeMod ??= import("three"));
let blankTexture: Texture | null = null;

let renderer: WebGLRenderer | null = null;
let kit: ShadingKit | null = null;
let onContextLost: ((e: Event) => void) | null = null;
let idleTimer: ReturnType<typeof setTimeout> | null = null;
/** One picture at a time: they share the renderer, and each parses its meshes in the worker pool. */
let queue: Promise<unknown> = Promise.resolve();

function cancelIdleDispose() {
  if (idleTimer !== null) {
    clearTimeout(idleTimer);
    idleTimer = null;
  }
}

function teardownRenderer() {
  cancelIdleDispose();
  if (renderer && onContextLost) {
    renderer.domElement.removeEventListener("webglcontextlost", onContextLost);
  }
  onContextLost = null;
  renderer?.dispose();
  renderer?.forceContextLoss();
  kit?.dispose();
  renderer = null;
  kit = null;
}

function scheduleIdleDispose() {
  cancelIdleDispose();
  idleTimer = setTimeout(() => {
    idleTimer = null;
    teardownRenderer();
  }, IDLE_DISPOSE_MS);
}

/**
 * Prefab `path` of repo `repoId` in clay, as an object URL; null when it has no mesh to draw.
 * Kept until the repo closes, and on disk once drawn whole. Downloads nothing: meshes whose LFS
 * objects aren't here are left out.
 */
export function clayPicture(repoId: number, path: string, signal?: AbortSignal): Promise<string | null> {
  const pictures = picturesOf(repoId);
  const p = pictures.get(path, () => picture(repoId, path, pictures));
  return raceAbort(
    p.then((res) => res.url),
    signal,
  );
}

async function picture(repoId: number, path: string, pictures: RepoPictures): Promise<Picture> {
  const info = await modelInfo(repoId, path, "worktree", false);
  if (!info.scene) {
    return { url: null, whole: true };
  }
  const key = await clayKey(info);
  const known = pictures.known(path, key);
  if (known) {
    return { url: known, whole: true };
  }
  const kept = await keptPicture(repoId, key);
  if (kept) {
    // Kept empty: the prefab has no mesh to draw.
    return { url: pictures.add(path, key, kept), whole: true };
  }
  const drawn = queue.then(() => draw(repoId, path, info));
  queue = drawn.catch(() => {});
  const { png, whole } = await drawn;
  if (whole) {
    void keepPicture(repoId, key, png ?? new Blob());
  }
  return { url: pictures.add(path, whole ? key : null, png), whole };
}

/** The picture, null when there's no mesh to draw; `whole` when no mesh failed to load. */
async function draw(repoId: number, path: string, info: ModelInfo): Promise<{ png: Blob | null; whole: boolean }> {
  const [{ Box3, PerspectiveCamera, Scene, Sphere, Texture, WebGLRenderer }, { ShadingKit }] = await Promise.all([
    loadThree(),
    import("$lib/model/materials"),
  ]);
  blankTexture ??= new Texture();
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
    loadTexture: () => blankTexture!,
    shareMaterials: false,
  });
  cancelIdleDispose();
  if (!renderer) {
    const canvas = document.createElement("canvas");
    onContextLost = (e: Event) => {
      e.preventDefault();
      renderer = null;
      kit = null;
    };
    canvas.addEventListener("webglcontextlost", onContextLost);
    renderer = new WebGLRenderer({ canvas, antialias: true, alpha: true });
  }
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
    const radius = Math.max(sphere.radius, 1e-3);
    const aspect = CLAY_W / CLAY_H;
    const camera = new PerspectiveCamera(FOV, aspect, radius / 100, radius * 100);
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
    scheduleIdleDispose();
    for (const d of owned) {
      d.dispose();
    }
  }
}
