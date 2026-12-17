import { call } from "./client";
import type { ComparePoint, Side } from "./repo";

/** A file version as the backend names it (`image::Version`). */
export type FileVersion =
  | "head"
  | "index"
  | "worktree"
  | "yours"
  | "theirs"
  | "draft"
  | { commit: string }
  | { parent: string };

export type ModelKind = "fbx" | "obj" | "gltf" | "glb" | "prefab" | "asset";

/** Keys for one property of the object at `path`, relative to the Animator. */
export interface ClipTrack {
  path: string;
  property: "position" | "quaternion" | "scale";
  times: number[];
  values: number[];
}

export type ClipSource =
  | { type: "curves"; duration: number; looping: boolean; tracks: ClipTrack[] }
  | { type: "model"; path: string; take: string };

/** A clip the Animator on `node` can play. */
export interface SceneClip {
  node: number;
  name: string;
  source: ClipSource;
}

export interface TextureSlot {
  property: string;
  path: string;
  key: string | null;
  tiling: [number, number];
  offset: [number, number];
}

/** A Unity material reduced to what a standard PBR material shows. */
export interface ModelMaterial {
  name: string;
  path: string | null;
  shader: string;
  approximated: boolean;
  unlit: boolean;
  /** Drawn in Unity's transparent queue; only then does the colour's alpha show. */
  transparent: boolean;
  color: [number, number, number, number];
  baseMap: string | null;
  normalMap: string | null;
  /** Names for the maps' contents at this version, for reusing loaded textures. */
  baseMapKey: string | null;
  normalMapKey: string | null;
  tiling: [number, number];
  offset: [number, number];
  metallic: number;
  smoothness: number;
  missing: boolean;
  /** An approximated shader's assigned textures, for picking the base map. */
  textures: TextureSlot[];
  /** The property `baseMap` came from. */
  baseProperty: string | null;
  /** An approximated shader's texture properties that look like a colour, likeliest first. */
  baseCandidates: string[];
}

export type MeshRef =
  | { type: "asset"; path: string; name: string | null; id: string | null; scale: number }
  | { type: "builtin"; name: "Cube" | "Sphere" | "Capsule" | "Cylinder" | "Plane" | "Quad" }
  | { type: "missing" }
  /** A Mesh stored inside the scene or prefab file itself, served as GLB by its fileID; `key` names its content. */
  | { type: "inline"; path: string; id: string; key: string }
  /** A Unity Terrain: its TerrainData asset, served as GLB with its painted layers baked; `key` names its content. */
  | { type: "terrain"; path: string; key: string | null };

/** One GameObject of an assembled prefab, already in three.js's right-handed space. */
export interface ModelNode {
  name: string;
  parent: number | null;
  position: [number, number, number];
  rotation: [number, number, number, number];
  scale: [number, number, number];
  active: boolean;
  mesh: MeshRef | null;
  materials: number[];
  skinned: boolean;
  controller: string | null;
}

export interface ModelScene {
  nodes: ModelNode[];
  missing: string[];
  clips: SceneClip[];
}

export interface ModelInfo {
  kind: ModelKind;
  /** A name for the file's content at this version (blob id, or a work-tree file's size and time). */
  key: string | null;
  materials: ModelMaterial[];
  /** Material name inside the model → index in `materials`. */
  remaps: Record<string, number>;
  scale: number;
  scene: ModelScene | null;
  /** Gitignored files used from disk (asset packs kept out of git): the same in every version. */
  fromDisk: number;
  /** A scene's or prefab's model files, by path, so their infos needn't be asked for one by one. */
  models?: Record<string, ModelInfo>;
}

export interface UnityPropChange {
  property: string;
  before: string | null;
  after: string | null;
  beforeDisplay: string | null;
  afterDisplay: string | null;
}

export interface UnityObjectChange {
  fileId: string;
  objectPath: string;
  component: string;
  kind: "added" | "removed" | "modified";
  properties: UnityPropChange[];
}

export interface UnityYamlDiff {
  path: string;
  addedObjects: number;
  removedObjects: number;
  modifiedProperties: number;
  objects: UnityObjectChange[];
}

/** What a Unity YAML-extension file holds, for picking its viewer. */
export interface UnityAssetInfo {
  /** Stored in Unity's binary format (Asset Serialization isn't Force Text). */
  binary: boolean;
  /** Unity class id of the first object: 114 MonoBehaviour, 43 Mesh, 21 Material… */
  classId: number | null;
  size: number;
  /** GameObjects in the file. */
  objects: number;
}

export interface CurveKey {
  time: number;
  value: number;
  /** null: an infinite slope, the curve holds then steps. */
  inSlope: number | null;
  outSlope: number | null;
}

export type TrackState = "same" | "changed" | "added" | "removed";

export interface CurveTrack {
  path: string;
  label: string;
  before: CurveKey[] | null;
  after: CurveKey[] | null;
  state: TrackState;
  /** Quaternion rotation shown as Euler angles at its keys, joined by lines. */
  approximated: boolean;
}

export interface FlipbookTrack {
  path: string;
  label: string;
  before: [number, string][] | null;
  after: [number, string][] | null;
  state: TrackState;
}

/** A `.anim` clip's curves compared across two versions. */
export interface ClipCurves {
  name: string;
  duration: number;
  looping: boolean;
  sampleRate: number;
  tracks: CurveTrack[];
  flipbooks: FlipbookTrack[];
  keysBefore: number | null;
  keysAfter: number;
  /** Why the earlier version couldn't be read; its curves are left out. */
  beforeError: string | null;
}

/** One sprite of a texture, in Unity pixels (origin bottom-left). */
export interface Sprite {
  name: string;
  /** `[x, y, width, height]`; all 0 for a Single sprite (the whole texture). */
  rect: [number, number, number, number];
  pivot: [number, number];
  /** 9-slice borders: `[left, bottom, right, top]`. */
  border: [number, number, number, number];
}

export interface SpriteChange {
  name: string;
  kinds: ("added" | "removed" | "moved" | "resized" | "pivot" | "border")[];
  note: string;
}

/** A texture's slicing at two versions, from its `.meta`. */
export interface SpriteSheet {
  mode: "single" | "multiple" | "none";
  before: Sprite[] | null;
  after: Sprite[];
  changes: SpriteChange[];
}

/** An MP4 / MOV's video track, read from its boxes. */
export interface VideoInfo {
  codec: string;
  width: number;
  height: number;
  duration: number;
  fps: number | null;
  frames: number | null;
  /** Whole-file bits per second. */
  bitrate: number | null;
  audioCodec: string | null;
}

/** The tables of a CSV / TSV / JSON file or ScriptableObject, compared across two versions. */
export interface DataTables {
  /** "CSV", "JSON", "ScriptableObject · BoatDatabase"… */
  kind: string;
  /** The earlier version had the file, so rows carry changes. */
  compared: boolean;
  tables: TableDiff[];
}

export interface TableDiff {
  name: string;
  columns: string[];
  addedColumns: string[];
  removedColumns: string[];
  /** The column rows were matched by; null when matched by position. */
  key: string | null;
  rows: RowDiff[];
  rowCount: number;
  changed: number;
  changedCells: number;
  added: number;
  removed: number;
  truncated: boolean;
}

export interface RowDiff {
  state: "same" | "changed" | "added" | "removed";
  /** Per column `[old, new]`; null where that version has no such cell. */
  cells: [string | null, string | null][];
}

/** One version of a sound file, decoded in Rust. */
export interface AudioInfo {
  format: string;
  codec: string;
  /** The file's own rate. */
  sampleRate: number;
  channels: number;
  bitsPerSample: number | null;
  frames: number;
  duration: number;
  peakDbfs: number | null;
  loudnessLufs: number | null;
  /** Per channel, `[min, max]` pairs across the whole file. */
  peaks: [number, number][][];
}

/** Everything a `.mat` sets, for the material viewer. */
export interface MaterialView {
  material: ModelMaterial;
  properties: MaterialProperty[];
  keywords: string[];
  /** -1: the shader's own queue. */
  renderQueue: number | null;
}

export interface MaterialProperty {
  key: string;
  label: string;
  value: string;
  color: [number, number, number, number] | null;
  /** Left over from an earlier shader. */
  stale: boolean;
}

/** A font file's names, metrics and glyphs, for the font viewer. */
export interface FontInfo {
  /** "TrueType", "OpenType (CFF)", prefixed "WOFF · " / "WOFF2 · ", suffixed " · collection". */
  format: string;
  faces: number;
  family: string | null;
  style: string | null;
  version: string | null;
  weight: number;
  italic: boolean;
  unitsPerEm: number;
  ascender: number;
  descender: number;
  lineGap: number;
  xHeight: number | null;
  capHeight: number | null;
  glyphCount: number;
  axes: { tag: string; name: string | null; min: number; default: number; max: number }[];
  /** Every mapped Unicode code point, ascending. */
  codepoints: number[];
  /** Outline hash per code point (same order); 0 for an empty glyph. */
  outlines: number[];
}

export type UnityDiffTarget =
  | { kind: "worktree"; side: Side }
  | { kind: "commit"; commit: string }
  | { kind: "compare"; from: ComparePoint; to: ComparePoint };

export type AssetKind = "clip" | "material";

export interface ViewerCommands {
  warm_textures: { args: { id: number; sides: WarmSide[]; max: number; bc: boolean }; result: null };
  unity_diff: { args: { id: number; target: UnityDiffTarget; path: string }; result: UnityYamlDiff };
  model_info: { args: { id: number; path: string; version: FileVersion; fetch?: boolean }; result: ModelInfo };
  file_stamp: { args: { id: number; path: string }; result: string };
  unity_asset_info: { args: { id: number; path: string; version: FileVersion }; result: UnityAssetInfo };
  open_version: { args: { id: number; path: string; version: FileVersion; label: string }; result: string };
  clip_curves: { args: { id: number; path: string; before?: FileVersion | null; after: FileVersion }; result: ClipCurves };
  asset_users: { args: { id: number; kind: AssetKind; path: string; version: FileVersion }; result: string[] };
  sprite_sheet: { args: { id: number; texture: string; before?: FileVersion | null; after: FileVersion }; result: SpriteSheet };
  video_info: { args: { id: number; path: string; version: FileVersion }; result: VideoInfo };
  data_tables: { args: { id: number; path: string; before?: FileVersion | null; after: FileVersion }; result: DataTables };
  audio_info: { args: { id: number; path: string; version: FileVersion }; result: AudioInfo };
  material_view: { args: { id: number; path: string; version: FileVersion }; result: MaterialView };
  font_info: { args: { id: number; path: string; version: FileVersion; face?: number }; result: FontInfo };
}

/** One side's images to prepare for 3D. */
export interface WarmSide {
  version: FileVersion;
  paths: string[];
}

export const warmTextures = (id: number, sides: WarmSide[], max: number, bc: boolean) => call("warm_textures", { id, sides, max, bc });
export const worktreeUnityDiff = (id: number, path: string, side: Side) =>
  call("unity_diff", { id, target: { kind: "worktree", side }, path });
export const commitUnityDiff = (id: number, commit: string, path: string) =>
  call("unity_diff", { id, target: { kind: "commit", commit }, path });
/** With `fetch` false, LFS objects aren't downloaded: files not here are left out. */
export const modelInfo = (id: number, path: string, version: FileVersion, fetch?: boolean) =>
  call("model_info", { id, path, version, ...(fetch === undefined ? {} : { fetch }) });
/** Changes only when what the working copy's viewer of `path` shows does, unlike a status read. */
export const fileStamp = (id: number, path: string) => call("file_stamp", { id, path });
export const unityAssetInfo =(id: number, path: string, version: FileVersion) => call("unity_asset_info", { id, path, version });
/** Writes `path` at `version` to a temp copy, opens it in its default app, and returns where. */
export const openVersion = (id: number, path: string, version: FileVersion, label: string) =>
  call("open_version", { id, path, version, label });
export const clipCurves = (id: number, path: string, before: FileVersion | null, after: FileVersion) =>
  call("clip_curves", { id, path, before, after });
export const clipUsers = (id: number, path: string, version: FileVersion) =>
  call("asset_users", { id, kind: "clip", path, version });
export const spriteSheet = (id: number, texture: string, before: FileVersion | null, after: FileVersion) =>
  call("sprite_sheet", { id, texture, before, after });
export const videoInfo = (id: number, path: string, version: FileVersion) => call("video_info", { id, path, version });
export const dataTables = (id: number, path: string, before: FileVersion | null, after: FileVersion) =>
  call("data_tables", { id, path, before, after });
export const audioInfo = (id: number, path: string, version: FileVersion) => call("audio_info", { id, path, version });
export const materialView = (id: number, path: string, version: FileVersion) => call("material_view", { id, path, version });
export const materialUsers = (id: number, path: string, version: FileVersion) =>
  call("asset_users", { id, kind: "material", path, version });
export const fontInfo = (id: number, path: string, version: FileVersion, face?: number) =>
  call("font_info", { id, path, version, ...(face === undefined ? {} : { face }) });
