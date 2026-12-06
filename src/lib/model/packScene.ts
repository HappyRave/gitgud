import {
  AmbientLight,
  AnimationClip,
  Bone,
  BufferAttribute,
  BufferGeometry,
  Color,
  DirectionalLight,
  Group,
  HemisphereLight,
  Line,
  LineBasicMaterial,
  LineSegments,
  type Material,
  Matrix4,
  Mesh,
  MeshBasicMaterial,
  MeshLambertMaterial,
  MeshPhongMaterial,
  MeshPhysicalMaterial,
  MeshStandardMaterial,
  Object3D,
  OrthographicCamera,
  PerspectiveCamera,
  PointLight,
  Points,
  PointsMaterial,
  Skeleton,
  SkinnedMesh,
  SpotLight,
  Texture,
  Vector2,
} from "three";

type Typed = Float32Array | Uint32Array | Uint16Array | Int16Array | Uint8Array | Int8Array | Int32Array;

interface PackedAttribute {
  array: Typed;
  itemSize: number;
  normalized: boolean;
}

interface PackedGeometry {
  attributes: Record<string, PackedAttribute>;
  morph: Record<string, PackedAttribute[]>;
  morphRelative: boolean;
  index: Uint32Array | Uint16Array | null;
  groups: { start: number; count: number; materialIndex?: number }[];
}

/** A texture slot: what to load on the main thread (a file the model names, or bytes it embeds), and how it maps. */
export interface PackedTexture {
  ref: string | null;
  embedded: { bytes: ArrayBuffer; type: string } | null;
  /** The loader's orientation: FBX textures are flipped (three's default), glTF ones aren't. */
  flipY: boolean;
  props: Record<string, Value>;
}

type Value = number | boolean | string | { color: number } | { vec2: [number, number] };

interface PackedMaterial {
  type: string;
  props: Record<string, Value>;
  maps: Record<string, PackedTexture>;
}

interface PackedNode {
  type: string;
  name: string;
  /** Index of the parent node; -1 for the root. */
  parent: number;
  position: number[];
  quaternion: number[];
  scale: number[];
  visible: boolean;
  userData: Record<string, unknown>;
  geometry?: number;
  materials?: number[];
  morph?: { dictionary: Record<string, number>; influences: number[] };
  skin?: { bones: number[]; inverses: Float32Array; bindMatrix: number[]; bindMode: string };
  /** A light's or camera's own settings. */
  props?: Record<string, Value>;
  /** A directional or spot light's target node. */
  target?: number;
}

/** A model file parsed in a worker: everything `loadModel` draws, in buffers it can hand over. */
export interface PackedScene {
  nodes: PackedNode[];
  geometries: PackedGeometry[];
  materials: PackedMaterial[];
  clips: ReturnType<typeof AnimationClip.toJSON>[];
}

/** What a model texture is recorded as while a worker parses: loaded later, on the main thread. */
export interface TextureRecord {
  ref?: string;
  embedded?: { bytes: ArrayBuffer; type: string };
}

const MATERIALS: Record<string, new () => Material> = {
  MeshStandardMaterial,
  MeshPhysicalMaterial,
  MeshPhongMaterial,
  MeshLambertMaterial,
  MeshBasicMaterial,
  LineBasicMaterial,
  PointsMaterial,
};

const NODE_PROPS = [
  "color",
  "groundColor",
  "intensity",
  "distance",
  "decay",
  "angle",
  "penumbra",
  "fov",
  "aspect",
  "near",
  "far",
  "zoom",
  "left",
  "right",
  "top",
  "bottom",
];

/** Material and texture fields that aren't settings: ids, caches, callbacks, what three works out. */
const SKIPPED = new Set(["uuid", "id", "type", "version", "userData", "image", "source", "mipmaps", "pmremVersion"]);

function value(v: unknown): Value | undefined {
  if (typeof v === "number" || typeof v === "boolean" || typeof v === "string") {
    return v;
  }
  if (v instanceof Color) {
    return { color: v.getHex() };
  }
  if (v instanceof Vector2) {
    return { vec2: [v.x, v.y] };
  }
  return undefined;
}

/** The plain settings of `o` (a material, a texture, a light), private `_x` fields under their setter's name. */
function settings(o: object, only?: string[]): Record<string, Value> {
  const out: Record<string, Value> = {};
  for (const [key, v] of Object.entries(o)) {
    const name = key.startsWith("_") ? key.slice(1) : key;
    if (SKIPPED.has(name) || name.startsWith("is") || (only && !only.includes(name))) {
      continue;
    }
    const packed = value(v);
    if (packed !== undefined) {
      out[name] = packed;
    }
  }
  return out;
}

function isWritable(o: object, key: string): boolean {
  for (let p: object | null = o; p; p = Object.getPrototypeOf(p)) {
    const d = Object.getOwnPropertyDescriptor(p, key);
    if (d) {
      return d.writable === true || typeof d.set === "function";
    }
  }
  return true;
}

function apply(o: object, props: Record<string, Value>) {
  const target = o as Record<string, unknown>;
  for (const [key, v] of Object.entries(props)) {
    const current = target[key];
    if (typeof v === "object" && "color" in v) {
      if (current instanceof Color) {
        current.setHex(v.color);
      }
    } else if (typeof v === "object" && "vec2" in v) {
      if (current instanceof Vector2) {
        current.set(v.vec2[0], v.vec2[1]);
      }
    } else if (key in target && isWritable(target, key)) {
      target[key] = v;
    }
  }
}

function attribute(a: BufferAttribute, transfer: Set<ArrayBuffer>): PackedAttribute {
  let array = a.array as Typed;
  if ((a as unknown as { isInterleavedBufferAttribute?: boolean }).isInterleavedBufferAttribute) {
    // A glTF interleaved view: copied out, so each attribute stands alone.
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
  return { array, itemSize: a.itemSize, normalized: a.normalized };
}

function unattribute(a: PackedAttribute) {
  return new BufferAttribute(a.array, a.itemSize, a.normalized);
}

/**
 * Packs `root` (a loader's result) and `clips` for the main thread, listing the buffers to
 * transfer. `recorded` says what each texture is to load (see `readScene`).
 */
export function packScene(
  root: Object3D,
  clips: AnimationClip[],
  recorded: (t: Texture) => TextureRecord,
): { packed: PackedScene; transfer: ArrayBuffer[] } {
  const transfer = new Set<ArrayBuffer>();
  const nodes: PackedNode[] = [];
  const index = new Map<Object3D, number>();
  const geometries: PackedGeometry[] = [];
  const geometryIndex = new Map<BufferGeometry, number>();
  const materials: PackedMaterial[] = [];
  const materialIndex = new Map<Material, number>();

  const texture = (t: Texture): PackedTexture => {
    const rec = recorded(t);
    if (rec.embedded) {
      transfer.add(rec.embedded.bytes);
    }
    return { ref: rec.ref ?? null, embedded: rec.embedded ?? null, flipY: t.flipY, props: settings(t) };
  };

  const material = (m: Material): number => {
    let at = materialIndex.get(m);
    if (at === undefined) {
      const maps: Record<string, PackedTexture> = {};
      for (const [key, v] of Object.entries(m)) {
        if (v instanceof Texture && key !== "envMap") {
          maps[key] = texture(v);
        }
      }
      at = materials.push({ type: MATERIALS[m.type] ? m.type : "MeshStandardMaterial", props: settings(m), maps }) - 1;
      materialIndex.set(m, at);
    }
    return at;
  };

  const geometry = (g: BufferGeometry): number => {
    let at = geometryIndex.get(g);
    if (at === undefined) {
      const attributes: Record<string, PackedAttribute> = {};
      for (const [name, a] of Object.entries(g.attributes)) {
        attributes[name] = attribute(a as BufferAttribute, transfer);
      }
      const morph: Record<string, PackedAttribute[]> = {};
      for (const [name, list] of Object.entries(g.morphAttributes)) {
        morph[name] = list.map((a) => attribute(a as BufferAttribute, transfer));
      }
      const ix = (g.index?.array as Uint32Array | Uint16Array | undefined) ?? null;
      if (ix) {
        transfer.add(ix.buffer as ArrayBuffer);
      }
      at = geometries.push({ attributes, morph, morphRelative: g.morphTargetsRelative, index: ix, groups: g.groups.map((x) => ({ ...x })) }) - 1;
      geometryIndex.set(g, at);
    }
    return at;
  };

  root.traverse((o) => {
    index.set(o, nodes.length);
    const node: PackedNode = {
      type: o.type,
      name: o.name,
      parent: o.parent && index.has(o.parent) ? index.get(o.parent)! : -1,
      position: o.position.toArray(),
      quaternion: o.quaternion.toArray(),
      scale: o.scale.toArray(),
      visible: o.visible,
      userData: o.userData,
    };
    const mesh = o as Mesh;
    if (mesh.isMesh || (o as Line).isLine || (o as Points).isPoints) {
      node.geometry = geometry(mesh.geometry);
      node.materials = (Array.isArray(mesh.material) ? mesh.material : [mesh.material]).map(material);
      if (mesh.morphTargetDictionary && mesh.morphTargetInfluences) {
        node.morph = { dictionary: { ...mesh.morphTargetDictionary }, influences: [...mesh.morphTargetInfluences] };
      }
    }
    if ((o as { isLight?: boolean }).isLight || (o as { isCamera?: boolean }).isCamera) {
      node.props = settings(o, NODE_PROPS);
    }
    nodes.push(node);
  });

  // Skeletons and light targets name other nodes, all indexed now.
  root.traverse((o) => {
    const node = nodes[index.get(o)!];
    const skinned = o as SkinnedMesh;
    if (skinned.isSkinnedMesh && skinned.skeleton) {
      const inverses = new Float32Array(skinned.skeleton.boneInverses.length * 16);
      skinned.skeleton.boneInverses.forEach((m, i) => inverses.set(m.elements, i * 16));
      transfer.add(inverses.buffer);
      node.skin = {
        bones: skinned.skeleton.bones.map((b) => index.get(b) ?? -1),
        inverses,
        bindMatrix: skinned.bindMatrix.toArray(),
        bindMode: skinned.bindMode,
      };
    }
    const target = (o as DirectionalLight).target;
    if (target && index.has(target)) {
      node.target = index.get(target);
    }
  });

  return {
    packed: { nodes, geometries, materials, clips: clips.map((c) => AnimationClip.toJSON(c)) },
    transfer: [...transfer],
  };
}

function node(p: PackedNode, geometries: BufferGeometry[], materials: Material[]): Object3D {
  const mats = () => {
    const list = (p.materials ?? []).map((i) => materials[i]);
    return list.length > 1 ? list : list[0];
  };
  const g = () => geometries[p.geometry ?? 0];
  switch (p.type) {
    case "SkinnedMesh":
      return new SkinnedMesh(g(), mats());
    case "Mesh":
      return new Mesh(g(), mats());
    case "LineSegments":
      return new LineSegments(g(), mats());
    case "Line":
      return new Line(g(), mats());
    case "Points":
      return new Points(g(), mats());
    case "Bone":
      return new Bone();
    case "Group":
      return new Group();
    case "PointLight":
      return new PointLight();
    case "SpotLight":
      return new SpotLight();
    case "DirectionalLight":
      return new DirectionalLight();
    case "AmbientLight":
      return new AmbientLight();
    case "HemisphereLight":
      return new HemisphereLight();
    case "PerspectiveCamera":
      return new PerspectiveCamera();
    case "OrthographicCamera":
      return new OrthographicCamera();
    default:
      return new Object3D();
  }
}

/**
 * Rebuilds a packed scene. `load(url, flip)` loads a texture the model names (a file, or a
 * blob URL made of embedded bytes); the blob URLs made are returned, to revoke once loaded.
 */
export function unpackScene(
  p: PackedScene,
  load: (url: string, flip: boolean) => Texture,
): { root: Object3D; clips: AnimationClip[]; blobs: string[] } {
  const blobs: string[] = [];
  const texture = (t: PackedTexture): Texture | null => {
    let url = t.ref;
    if (t.embedded) {
      url = URL.createObjectURL(new Blob([t.embedded.bytes], { type: t.embedded.type }));
      blobs.push(url);
    }
    if (!url) {
      return null;
    }
    const out = load(url, t.flipY);
    const { flipY: _ignored, ...props } = t.props;
    apply(out, props);
    return out;
  };
  const materials = p.materials.map((m) => {
    const out = new (MATERIALS[m.type] ?? MeshStandardMaterial)();
    apply(out, m.props);
    for (const [slot, t] of Object.entries(m.maps)) {
      const loaded = texture(t);
      if (loaded) {
        (out as unknown as Record<string, Texture>)[slot] = loaded;
      }
    }
    out.needsUpdate = true;
    return out;
  });
  const geometries = p.geometries.map((pg) => {
    const g = new BufferGeometry();
    for (const [name, a] of Object.entries(pg.attributes)) {
      g.setAttribute(name, unattribute(a));
    }
    for (const [name, list] of Object.entries(pg.morph)) {
      (g.morphAttributes as Record<string, BufferAttribute[]>)[name] = list.map(unattribute);
    }
    g.morphTargetsRelative = pg.morphRelative;
    if (pg.index) {
      g.setIndex(new BufferAttribute(pg.index, 1));
    }
    for (const x of pg.groups) {
      g.addGroup(x.start, x.count, x.materialIndex);
    }
    return g;
  });
  const objects = p.nodes.map((pn) => {
    const o = node(pn, geometries, materials);
    o.name = pn.name;
    o.position.fromArray(pn.position);
    o.quaternion.fromArray(pn.quaternion);
    o.scale.fromArray(pn.scale);
    o.visible = pn.visible;
    o.userData = pn.userData;
    if (pn.props) {
      apply(o, pn.props);
    }
    if (pn.morph) {
      const mesh = o as Mesh;
      mesh.morphTargetDictionary = pn.morph.dictionary;
      mesh.morphTargetInfluences = pn.morph.influences;
    }
    return o;
  });
  let root: Object3D | null = null;
  p.nodes.forEach((pn, i) => {
    if (pn.parent < 0) {
      root ??= objects[i];
    } else {
      objects[pn.parent].add(objects[i]);
    }
    if (pn.target !== undefined) {
      (objects[i] as DirectionalLight).target = objects[pn.target];
    }
  });
  if (!root) {
    throw new Error("a packed model with no root");
  }
  const top: Object3D = root;
  top.updateMatrixWorld(true);
  p.nodes.forEach((pn, i) => {
    if (pn.skin) {
      // A bone outside the file's tree (never seen in practice) stays at rest.
      const bones = pn.skin.bones.map((b) => (b >= 0 ? (objects[b] as Bone) : new Bone()));
      const inverses = pn.skin.bones.map((_, k) => new Matrix4().fromArray(pn.skin!.inverses, k * 16));
      const mesh = objects[i] as SkinnedMesh;
      mesh.bindMode = pn.skin.bindMode as SkinnedMesh["bindMode"];
      mesh.bind(new Skeleton(bones, inverses), new Matrix4().fromArray(pn.skin.bindMatrix));
    }
  });
  return { root: top, clips: p.clips.map((c) => AnimationClip.parse(c)), blobs };
}
