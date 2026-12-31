import {
  AnimationClip,
  Box3,
  BoxGeometry,
  BufferGeometry,
  CapsuleGeometry,
  CylinderGeometry,
  EdgesGeometry,
  Float32BufferAttribute,
  Group,
  LineBasicMaterial,
  LineSegments,
  type Material,
  Mesh,
  MeshStandardMaterial,
  type Object3D,
  PlaneGeometry,
  Points,
  PointsMaterial,
  QuaternionKeyframeTrack,
  Sphere,
  SphereGeometry,
  Vector3,
  VectorKeyframeTrack,
} from "three";
import type { MeshRef, ModelInfo, ModelMaterial, ModelScene, SceneClip } from "$lib/api";
import { clone as cloneSkinned } from "three/examples/jsm/utils/SkeletonUtils.js";
import { modelCache } from "./cache";
import { loadShared, materialKey } from "./shared";
import { inlineBatcher } from "./inlineBatch";
import { type LoadedModel, loadModel, remapMaterials, TrackedFiles } from "./load";
import { Approximations } from "./approximations";
import { prefs } from "$lib/prefs.svelte";
import { fileName } from "$lib/text";
import { PARSER_VERSION } from "./geometryCache";
import type { Step } from "./progress";
import { type LoadTexture, MISSING_COLOR, materialFrom } from "./materials";
import { meshFileKind } from "./source";
import { unityFileId } from "./unityId";
import { framingCamera } from "./framing";

export interface PrefabContext {
  modelUrl: (path: string) => string;
  /** Several Meshes stored inside the scene or prefab `path`, as one bundle (see `meshBundle.ts`). */
  meshesUrl: (path: string, ids: string[]) => string;
  refUrl: (near: string) => (ref: string) => string;
  imageUrl: (path: string) => string;
  info: (path: string) => Promise<ModelInfo>;
  /** A TerrainData asset as GLB, its painted layers baked into its texture. */
  terrainUrl: (path: string) => string;
  /** Where gitgud keeps a model file's parsed meshes under `key`; without it nothing is kept. */
  geometryUrl?: (key: string) => string;
  loadTexture?: LoadTexture;
  /** When false, no material or terrain made here is ever given to another viewer. */
  shareMaterials?: boolean;
  /** Where to report the progress of the file `key`. */
  progress?: (key: string) => (step: Step) => void;
  /** A node's mesh arrived and replaced its placeholder, while the rest still loads. */
  onPiece?: (obj: Object3D) => void;
  /** Aborted when nobody will see this build: no more files, meshes or textures are asked for. */
  signal?: AbortSignal;
}

/**
 * A prefab that can show before its meshes load. `load()` starts loading them (once;
 * later calls return the same promise) and settles once all of them are in.
 */
export interface BuildingModel extends LoadedModel {
  load: () => Promise<LoadedModel>;
}

/** Faint dots marking where meshes will appear, one shared geometry and material for all. */
const placeholderGeometry = new BufferGeometry().setAttribute("position", new Float32BufferAttribute([0, 0, 0], 3));
const placeholderMaterial = new PointsMaterial({ color: "#9aa3ad", size: 4, sizeAttenuation: false, transparent: true, opacity: 0.55 });
placeholderGeometry.userData.shared = true;
placeholderMaterial.userData.shared = true;

function placeholder(): Points {
  const dot = new Points(placeholderGeometry, placeholderMaterial);
  dot.userData.placeholder = true;
  dot.raycast = () => {};
  return dot;
}

/** Node indices with a mesh, nearest to the default camera first, so what's in view fills in first. */
function nearestFirst(scene: ModelScene, objects: Object3D[]): number[] {
  const at = objects.map((o) => o.getWorldPosition(new Vector3()));
  const withMesh = scene.nodes.flatMap((n, i) => (n.mesh ? [i] : []));
  if (withMesh.length === 0) {
    return withMesh;
  }
  const camera = framingCamera(new Box3().setFromPoints(withMesh.map((i) => at[i])).getBoundingSphere(new Sphere()));
  const dist = at.map((p) => p.distanceToSquared(camera));
  return withMesh.sort((a, b) => dist[a] - dist[b]);
}

const builtins = new Map<string, BufferGeometry>();

/**
 * Unity's built-in primitive meshes, sized as Unity makes them: one shared geometry per kind, so
 * a scene's thousand cubes instance into one draw call.
 */
export function builtinGeometry(name: string): BufferGeometry {
  let geometry = builtins.get(name);
  if (!geometry) {
    geometry = makeBuiltin(name);
    geometry.userData.shared = true;
    builtins.set(name, geometry);
  }
  return geometry;
}

function makeBuiltin(name: string): BufferGeometry {
  switch (name) {
    case "Sphere":
      return new SphereGeometry(0.5, 32, 16);
    case "Capsule":
      return new CapsuleGeometry(0.5, 1, 8, 24);
    case "Cylinder":
      return new CylinderGeometry(0.5, 0.5, 2, 24);
    case "Plane":
      return new PlaneGeometry(10, 10).rotateX(-Math.PI / 2);
    case "Quad":
      return new PlaneGeometry(1, 1).rotateY(Math.PI);
    default:
      return new BoxGeometry(1, 1, 1);
  }
}

const missingGeometry = new EdgesGeometry(new BoxGeometry(1, 1, 1));
const missingMaterial = new LineBasicMaterial({ color: MISSING_COLOR });
missingGeometry.userData.shared = true;
missingMaterial.userData.shared = true;

function missingMesh(): Object3D {
  const box = new LineSegments(missingGeometry, missingMaterial);
  box.userData.missing = true;
  return box;
}

interface FbxTransform {
  scale?: number[];
  rotationPivot?: number[];
  scalingPivot?: number[];
  scalingOffset?: number[];
}

/**
 * Unity bakes an FBX node's pivots into its mesh, so the mesh's origin is the
 * rotation pivot; three.js keeps them in the node's transform instead. With
 * FBX's T·Roff·Rp·R·Rp⁻¹·Soff·Sp·S·Sp⁻¹, the part Unity's transform doesn't
 * carry is a translation of the geometry by (Soff + Sp − Rp) / S − Sp.
 */
export function pivotOffset(t: FbxTransform | undefined): Vector3 {
  const at = (v: number[] | undefined, i: number) => v?.[i] ?? 0;
  const out = new Vector3();
  for (let i = 0; i < 3; i++) {
    const s = at(t?.scale, i) || 1;
    out.setComponent(i, (at(t?.scalingOffset, i) + at(t?.scalingPivot, i) - at(t?.rotationPivot, i)) / s - at(t?.scalingPivot, i));
  }
  return out;
}

/** The mesh a Unity reference means: by name from the importer table, else by hashed fileID. */
function firstMesh(root: Object3D): Mesh | null {
  let found: Mesh | null = null;
  root.traverse((o) => {
    found ??= (o as Mesh).isMesh ? (o as Mesh) : null;
  });
  return found;
}

/** A loaded model's meshes by name and by Unity's hashed `fileID`, the first of each in traversal order. */
interface MeshIndex {
  byName: Map<string, Mesh>;
  byId: Map<string, Mesh>;
  /** The file's mesh when it has exactly one. */
  only: Mesh | null;
}

/** Built once per loaded model: a scene names the same file's meshes thousands of times, and each id is a 64-bit hash. */
const meshIndexes = new WeakMap<Object3D, MeshIndex>();

function meshIndex(root: Object3D): MeshIndex {
  let index = meshIndexes.get(root);
  if (index) {
    return index;
  }
  const byName = new Map<string, Mesh>();
  const byId = new Map<string, Mesh>();
  const seen = new Map<string, number>();
  let only: Mesh | null = null;
  let count = 0;
  root.traverse((o) => {
    const mesh = o as Mesh;
    if (!mesh.isMesh) {
      return;
    }
    count++;
    only = mesh;
    const raw = (o.userData.originalName as string | undefined) ?? o.name;
    const n = seen.get(raw) ?? 0;
    seen.set(raw, n + 1);
    for (const key of [raw, o.name]) {
      if (!byName.has(key)) {
        byName.set(key, mesh);
      }
    }
    const id = unityFileId("Mesh", raw, n);
    if (!byId.has(id)) {
      byId.set(id, mesh);
    }
  });
  index = { byName, byId, only: count === 1 ? only : null };
  meshIndexes.set(root, index);
  return index;
}

/** The mesh Unity means by `name` or `id`; a file's only mesh is the one whatever it is called (an OBJ without `o` / `g` lines). */
function findMesh(root: Object3D, name: string | null, id: string | null): Mesh | null {
  const index = meshIndex(root);
  const found = name !== null ? index.byName.get(name) : id !== null ? index.byId.get(id) : undefined;
  return found ?? index.only;
}

/** Turns a backend `ModelScene` into three.js objects, once every model file it uses has loaded. */
export function assemblePrefab(scene: ModelScene, materials: ModelMaterial[], ctx: PrefabContext): Promise<LoadedModel> {
  return buildPrefab(scene, materials, ctx).load();
}

/**
 * Turns a backend `ModelScene` into three.js objects at once, each mesh a
 * placeholder dot until `load()` brings its model file (nearest to the camera first).
 */
export function buildPrefab(scene: ModelScene, materials: ModelMaterial[], ctx: PrefabContext): BuildingModel {
  const models = new Map<string, Promise<LoadedModel>>();
  const infos = new Map<string, ModelInfo>();
  const made = new Map<number, Material>();
  const imported = new Map<string, Material>();
  const approximated = new Approximations();
  const missing = [...scene.missing];
  // No signal: materials are shared by content, so a texture begun here outlives this build.
  const textures = new TrackedFiles(null, ctx.progress?.("textures"));
  const loadTexture = ctx.loadTexture ?? textures.loadTexture;

  const bundled = inlineBatcher(ctx.meshesUrl, ctx.signal);
  // By content: the other side of a compare, and a later reopening, reuse the same mesh.
  const inline = (ref: { path: string; id: string; key: string }) => modelCache.model(`inline:${ref.key}`, () => bundled(ref.path, ref.id));

  const stopped = () => ctx.signal?.aborted === true;

  const model = (path: string) => {
    let p = models.get(path);
    if (!p) {
      if (stopped()) {
        return Promise.reject(ctx.signal!.reason);
      }
      const kind = meshFileKind(path);
      const report = ctx.progress?.(path);
      report?.({ phase: "request", name: fileName(path) });
      p = kind
        ? ctx.info(path).then((info) => {
            infos.set(path, info);
            return loadShared({
              kind,
              url: ctx.modelUrl(path),
              refUrl: ctx.refUrl(path),
              imageUrl: ctx.imageUrl,
              info,
              loadTexture,
              shareMaterials: ctx.shareMaterials,
              name: fileName(path),
              onProgress: report,
              geometryOnly: true,
              geometryCache:
                info.key && ctx.geometryUrl ? ctx.geometryUrl(`${kind}|${info.key}|${PARSER_VERSION}`) : undefined,
            });
          })
        : Promise.reject(new Error(`${path} is not a model file the viewer reads`));
      p.catch(() => report?.({ phase: "done" }));
      models.set(path, p);
    }
    return p;
  };

  /** The material `desc` describes, shared with every viewer when its content is named. */
  const makeMaterial = (desc: ModelMaterial): Material => {
    approximated.note(desc);
    const key = materialKey(desc);
    const make = () => materialFrom(desc, ctx.imageUrl, loadTexture);
    return key && ctx.shareMaterials !== false ? modelCache.material(key, make) : make();
  };

  const material = (ix: number): Material => {
    let m = made.get(ix);
    if (!m) {
      m = makeMaterial(materials[ix]);
      made.set(ix, m);
    }
    return m;
  };

  /** A model file's material by the import's index, made once per file and content. */
  const importedMaterial = (path: string, info: ModelInfo, ix: number): Material => {
    const id = `${path}|${ix}`;
    let m = imported.get(id);
    if (!m) {
      m = makeMaterial(info.materials[ix]);
      imported.set(id, m);
    }
    return m;
  };

  /** A terrain with its baked texture; by content, so an unchanged terrain loads once for both sides. */
  const terrain = (ref: { path: string; key: string | null }) => {
    const report = ctx.progress?.(ref.path);
    const load = () =>
      loadModel({
        kind: "glb",
        url: ctx.terrainUrl(ref.path),
        refUrl: (r) => r,
        imageUrl: ctx.imageUrl,
        info: null,
        name: fileName(ref.path),
        onProgress: report,
      });
    const own = ctx.shareMaterials === false ? "|own" : "";
    return ref.key ? modelCache.model(`terrain:${ref.key}|${prefs.textureMax}${own}`, load) : load();
  };

  const fallback = new MeshStandardMaterial({ color: "#bbbbbb", name: "(no material)" });
  const drawn = async (ref: MeshRef, mats: number[]): Promise<Object3D | null> => {
    if (stopped()) {
      return null;
    }
    const pick = (count: number) => {
      // An abandoned build's meshes are never seen: their materials' textures aren't fetched.
      if (stopped()) {
        return fallback;
      }
      const list = mats.map(material);
      return count > 1 && list.length > 1 ? list : (list[0] ?? fallback);
    };
    if (ref.type === "missing") {
      return missingMesh();
    }
    if (ref.type === "builtin") {
      return new Mesh(builtinGeometry(ref.name), pick(1));
    }
    if (ref.type === "inline") {
      try {
        const src = firstMesh((await inline(ref)).root);
        if (stopped()) {
          return null;
        }
        if (!src) {
          throw new Error("no mesh in it");
        }
        return new Mesh(src.geometry, pick(src.geometry.groups.length));
      } catch (e) {
        if (stopped()) {
          return null;
        }
        missing.push(`${ref.path} › Mesh &${ref.id}: ${e instanceof Error ? e.message : String(e)}`);
        return missingMesh();
      }
    }
    if (ref.type === "terrain") {
      try {
        const loadedTerrain = await terrain(ref);
        if (stopped()) {
          return null;
        }
        return loadedTerrain.root.clone();
      } catch (e) {
        if (stopped()) {
          return null;
        }
        // The backend's reason already names the file.
        missing.push(e instanceof Error ? e.message : String(e));
        return missingMesh();
      }
    }
    let loaded: LoadedModel;
    try {
      loaded = await model(ref.path);
    } catch (e) {
      if (stopped()) {
        return null;
      }
      missing.push(`${ref.path}: ${e instanceof Error ? e.message : String(e)}`);
      return missingMesh();
    }
    if (stopped()) {
      return null;
    }
    if (ref.name === null && ref.id === null) {
      const whole = cloneSkinned(loaded.root);
      const info = infos.get(ref.path);
      if (info) {
        remapMaterials(whole, info.remaps, (ix) => importedMaterial(ref.path, info, ix));
      }
      // The instance's own materials (an override on the model's root renderer) win slot by slot.
      if (mats.length > 0 && !stopped()) {
        whole.traverse((o) => {
          const mesh = o as Mesh;
          if (!mesh.isMesh) {
            return;
          }
          if (Array.isArray(mesh.material)) {
            mesh.material = mesh.material.map((m, i) => (i < mats.length ? material(mats[i]) : m));
          } else {
            mesh.material = material(mats[0]);
          }
        });
      }
      return whole;
    }
    // A Mesh .asset holds one mesh, referenced by its main fileID (4300000), not a hashed one.
    const src = meshFileKind(ref.path) === "asset" ? firstMesh(loaded.root) : findMesh(loaded.root, ref.name, ref.id);
    if (!src) {
      missing.push(`${ref.path} has no mesh ${ref.name ?? `with fileID ${ref.id}`}`);
      return missingMesh();
    }
    const fileScale = loaded.root.children[0]?.scale.x ?? 1;
    const mesh = new Mesh(src.geometry, pick(src.geometry.groups.length));
    mesh.scale.setScalar(fileScale);
    mesh.position.copy(pivotOffset(src.userData.transformData)).multiplyScalar(fileScale);
    return mesh;
  };

  const objects: Group[] = scene.nodes.map((n) => {
    const g = new Group();
    g.name = n.name;
    g.position.fromArray(n.position);
    g.quaternion.fromArray(n.rotation);
    g.scale.fromArray(n.scale);
    g.visible = n.active;
    return g;
  });
  const root = new Group();
  root.name = "(prefab)";
  scene.nodes.forEach((n, i) => (n.parent === null ? root : objects[n.parent]).add(objects[i]));
  root.updateMatrixWorld(true);
  const order = nearestFirst(scene, objects);
  const dots = new Map(order.map((i) => [i, placeholder()]));
  for (const [i, dot] of dots) {
    objects[i].add(dot);
  }

  let loading: Promise<LoadedModel> | null = null;
  const load = () => {
    if (loading) {
      return loading;
    }
    const pieces = order.map(async (i) => {
      const n = scene.nodes[i];
      const body = await drawn(n.mesh!, n.materials);
      if (stopped()) {
        return;
      }
      objects[i].remove(dots.get(i)!);
      if (body) {
        body.name = n.name;
        objects[i].add(body);
        ctx.onPiece?.(body);
      }
    });
    // Clips from model files load alongside the meshes, not one after another once they're in.
    const read = scene.clips.map((c) => sceneClip(c, objects[c.node], model));
    loading = Promise.all(pieces).then(async () => {
      const clips: AnimationClip[] = [];
      const clipRoots = new Map<AnimationClip, Object3D>();
      for (const [k, clip] of (await Promise.all(read)).entries()) {
        const c = scene.clips[k];
        if (clip instanceof AnimationClip) {
          clips.push(clip);
          clipRoots.set(clip, objects[c.node]);
        } else {
          missing.push(`Clip ${c.name} couldn't be read: ${clip}`);
        }
      }
      if (stopped()) {
        return building;
      }
      await textures.idle();
      ctx.progress?.("textures")({ phase: "done" });
      Object.assign(building, { clips, clipRoots, approximated: approximated.shaders, bases: approximated.bases, missing });
      return building;
    });
    return loading;
  };

  const building: BuildingModel = { root, clips: [], approximated: [], missing: [], clipRoots: new Map(), load };
  return building;
}

/** The object at Unity animation path `path` ("Body/Arm") under `from`. */
function byPath(from: Object3D, path: string): Object3D | null {
  let cur: Object3D | undefined = from;
  for (const part of path.split("/").filter(Boolean)) {
    cur = cur?.children.find((c) => c.name === part);
  }
  return cur ?? null;
}

/** The clip, or why it couldn't be read. */
async function sceneClip(c: SceneClip, animator: Object3D, model: (path: string) => Promise<LoadedModel>): Promise<AnimationClip | string> {
  if (c.source.type === "model") {
    const { path, take } = c.source;
    try {
      const loaded = await model(path);
      const found = loaded.clips.find((x) => x.name === take) ?? (loaded.clips.length === 1 ? loaded.clips[0] : null);
      return found
        ? Object.assign(found.clone(), { name: c.name })
        : `${path} has no take "${take}" (it has ${loaded.clips.map((x) => `"${x.name}"`).join(", ") || "none"})`;
    } catch (e) {
      return `${path}: ${e instanceof Error ? e.message : String(e)}`;
    }
  }
  const tracks = c.source.tracks.flatMap((t) => {
    const target = byPath(animator, t.path);
    if (!target) {
      return [];
    }
    const name = `${target.uuid}.${t.property}`;
    return [t.property === "quaternion" ? new QuaternionKeyframeTrack(name, t.times, t.values) : new VectorKeyframeTrack(name, t.times, t.values)];
  });
  return new AnimationClip(c.name, c.source.duration, tracks);
}
