import {
  AnimationClip,
  BufferAttribute,
  BufferGeometry,
  type Color,
  Group,
  type Material,
  Mesh,
  MeshStandardMaterial,
  type Object3D,
} from "three";
import type { LoadedModel } from "./load";

/** The attributes prefabs draw with; skinning and morphs aren't used there. */
const KEPT = ["position", "normal", "uv", "uv1", "color"] as const;

type Typed = Float32Array | Uint32Array | Uint16Array | Int16Array | Uint8Array | Int8Array;

export interface PackedMesh {
  name: string;
  originalName: string | null;
  transformData: unknown;
  attributes: { name: string; array: Typed; itemSize: number; normalized: boolean }[];
  index: Uint32Array | Uint16Array | null;
  groups: { start: number; count: number; materialIndex?: number }[];
  /** The file's materials on this mesh, one per group, for the import's remaps. */
  materials: { name: string; color: number }[];
}

/** A parsed FBX reduced to what prefabs and scenes use, in buffers a worker can hand over. */
export interface PackedModel {
  /** The file's unit scale (FBX centimetres to metres). */
  scale: number;
  /** Every mesh in traversal order, so hashed mesh IDs still match. */
  meshes: PackedMesh[];
  clips: ReturnType<typeof AnimationClip.toJSON>[];
}

/** Packs `root` (an FBXLoader result) and lists the buffers to transfer. */
export function packFbx(root: Object3D, scale: number, clips: AnimationClip[]): { packed: PackedModel; transfer: ArrayBuffer[] } {
  const meshes: PackedMesh[] = [];
  const transfer = new Set<ArrayBuffer>();
  root.traverse((o) => {
    const mesh = o as Mesh;
    if (!mesh.isMesh) {
      return;
    }
    const g = mesh.geometry;
    const attributes = KEPT.flatMap((name) => {
      const a = g.getAttribute(name) as (BufferAttribute & { isInterleavedBufferAttribute?: boolean }) | undefined;
      if (!a) {
        return [];
      }
      let array = a.array as Typed;
      if (a.isInterleavedBufferAttribute) {
        const Ctor = array.constructor as new (n: number) => Typed;
        const out = new Ctor(a.count * a.itemSize);
        for (let i = 0; i < a.count; i++) {
          for (let k = 0; k < a.itemSize; k++) {
            out[i * a.itemSize + k] = a.getComponent(i, k);
          }
        }
        array = out;
      }
      transfer.add(array.buffer as ArrayBuffer);
      return [{ name, array, itemSize: a.itemSize, normalized: a.normalized }];
    });
    const index = (g.index?.array as Uint32Array | Uint16Array | undefined) ?? null;
    if (index) {
      transfer.add(index.buffer as ArrayBuffer);
    }
    meshes.push({
      name: mesh.name,
      originalName: (mesh.userData.originalName as string | undefined) ?? null,
      transformData: mesh.userData.transformData ?? null,
      attributes,
      index,
      groups: g.groups.map((x) => ({ ...x })),
      materials: (Array.isArray(mesh.material) ? mesh.material : [mesh.material]).map((m) => ({
        name: m.name,
        color: (m as Material & { color?: Color }).color?.getHex() ?? 0xffffff,
      })),
    });
  });
  return { packed: { scale, meshes, clips: clips.map((c) => AnimationClip.toJSON(c)) }, transfer: [...transfer] };
}

/** Rebuilds a packed model the way `loadModel` returns one: a wrapper, the scaled file, its meshes. */
export function unpackFbx(p: PackedModel, importScale: number): LoadedModel {
  const file = new Group();
  file.scale.setScalar(p.scale * importScale);
  const made = new Map<string, MeshStandardMaterial>();
  const material = ({ name, color }: { name: string; color: number }) => {
    const key = `${name}|${color}`;
    let m = made.get(key);
    if (!m) {
      m = new MeshStandardMaterial({ name, color });
      made.set(key, m);
    }
    return m;
  };
  for (const m of p.meshes) {
    const g = new BufferGeometry();
    for (const a of m.attributes) {
      g.setAttribute(a.name, new BufferAttribute(a.array, a.itemSize, a.normalized));
    }
    if (m.index) {
      g.setIndex(new BufferAttribute(m.index, 1));
    }
    for (const x of m.groups) {
      g.addGroup(x.start, x.count, x.materialIndex);
    }
    const mats = m.materials.map(material);
    const mesh = new Mesh(g, mats.length > 1 ? mats : mats[0]);
    mesh.name = m.name;
    if (m.originalName !== null) {
      mesh.userData.originalName = m.originalName;
    }
    if (m.transformData !== null) {
      mesh.userData.transformData = m.transformData;
    }
    file.add(mesh);
  }
  const wrapper = new Group();
  wrapper.name = "(model)";
  wrapper.add(file);
  return { root: wrapper, clips: p.clips.map((c) => AnimationClip.parse(c)), approximated: [], missing: [] };
}
