import type { Side, Version, WarmSide } from "./bindings";
import { call } from "./client";

export type {
  AssetKind,
  AudioInfo,
  ClipCurves,
  ClipSource,
  CurveKey,
  CurveTrack,
  DataTables,
  FlipbookTrack,
  FontAxis,
  FontInfo,
  MaterialProperty,
  MaterialView,
  Material as ModelMaterial,
  MeshRef,
  ModelInfo,
  ModelKind,
  ModelNode,
  ModelScene,
  RowDiff,
  RowState,
  SceneClip,
  Sprite,
  SpriteChange,
  SpriteEdit,
  SpriteSheet,
  TableDiff,
  TextureSlot,
  Track as ClipTrack,
  UnityAssetInfo,
  UnityDiffTarget,
  UnityObjectChange,
  UnityPropChange,
  UnityYamlDiff,
  Version as FileVersion,
  VideoInfo,
  WarmSide,
} from "./bindings";

export const warmTextures = (id: number, sides: WarmSide[], max: number, bc: boolean) => call("warm_textures", { id, sides, max, bc });
export const worktreeUnityDiff = (id: number, path: string, side: Side) =>
  call("unity_diff", { id, target: { kind: "worktree", side }, path });
export const commitUnityDiff = (id: number, commit: string, path: string) =>
  call("unity_diff", { id, target: { kind: "commit", commit }, path });
/** With `fetch` false, LFS objects aren't downloaded: files not here are left out. */
export const modelInfo = (id: number, path: string, version: Version, fetch?: boolean) =>
  call("model_info", { id, path, version, ...(fetch === undefined ? {} : { fetch }) });
/** Changes only when what the working copy's viewer of `path` shows does, unlike a status read. */
export const fileStamp = (id: number, path: string) => call("file_stamp", { id, path });
export const unityAssetInfo = (id: number, path: string, version: Version) => call("unity_asset_info", { id, path, version });
/** Writes `path` at `version` to a temp copy, opens it in its default app, and returns where. */
export const openVersion = (id: number, path: string, version: Version, label: string) =>
  call("open_version", { id, path, version, label });
export const clipCurves = (id: number, path: string, before: Version | null, after: Version) =>
  call("clip_curves", { id, path, before, after });
export const clipUsers = (id: number, path: string, version: Version) =>
  call("asset_users", { id, kind: "clip", path, version });
export const spriteSheet = (id: number, texture: string, before: Version | null, after: Version) =>
  call("sprite_sheet", { id, texture, before, after });
export const videoInfo = (id: number, path: string, version: Version) => call("video_info", { id, path, version });
export const dataTables = (id: number, path: string, before: Version | null, after: Version) =>
  call("data_tables", { id, path, before, after });
export const audioInfo = (id: number, path: string, version: Version) => call("audio_info", { id, path, version });
export const materialView = (id: number, path: string, version: Version) => call("material_view", { id, path, version });
export const materialUsers = (id: number, path: string, version: Version) =>
  call("asset_users", { id, kind: "material", path, version });
export const fontInfo = (id: number, path: string, version: Version, face?: number) =>
  call("font_info", { id, path, version, ...(face === undefined ? {} : { face }) });
