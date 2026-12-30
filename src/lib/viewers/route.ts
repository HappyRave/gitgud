import { type ImageAt, isImage, protocolUrl, versionQuery } from "$lib/images";
import { isUnityYaml } from "$lib/unity";

/** The visual viewers gitgud has beside the text diff (R7). */
export type ViewerKind = "model" | "material" | "font" | "audio" | "video" | "pdf" | "table" | "atlas" | "curves" | "scene" | "asset";

/** Visual (the viewer), Structure (Unity's structural diff) or Source (the text diff). */
export type ViewMode = "visual" | "structure" | "source";

/** File extension → viewer. A format without an entry uses the text or structural diff. */
const BY_EXT: Record<string, ViewerKind> = {
  prefab: "model",
  fbx: "model",
  obj: "model",
  gltf: "model",
  glb: "model",
  asset: "asset",
  mat: "material",
  anim: "curves",
  unity: "scene",
  pdf: "pdf",
  mp4: "video",
  m4v: "video",
  mov: "video",
  webm: "video",
  spriteatlas: "table",
  csv: "table",
  tsv: "table",
  json: "table",
  wav: "audio",
  ogg: "audio",
  mp3: "audio",
  flac: "audio",
  aif: "audio",
  aiff: "audio",
  aifc: "audio",
  caf: "audio",
  m4a: "audio",
  ttf: "font",
  otf: "font",
  ttc: "font",
  woff: "font",
  woff2: "font",
};

const BINARY = new Set<ViewerKind>(["font", "audio", "video", "pdf"]);
const BINARY_MODELS = /\.(fbx|glb)$/i;

const ext = (path: string) => {
  const dot = path.lastIndexOf(".");
  const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return dot <= slash ? "" : path.slice(dot + 1).toLowerCase();
};

/** For `X.meta`, the asset `X` it describes; otherwise null. */
export function metaTarget(path: string): string | null {
  return /\.meta$/i.test(path) ? path.slice(0, -5) : null;
}

/**
 * The viewer for `path`, or null when it has none. A `.meta` file opens its asset's
 * viewer (the import settings changed); an image's `.meta` opens the sprite-sheet
 * view, which holds its slicing. `.asset` needs the file's first object to
 * pick between the grid and 3D, so it comes back as "asset".
 */
export function viewerFor(path: string): ViewerKind | null {
  const target = metaTarget(path);
  if (target) {
    return isImage(target) ? "atlas" : viewerFor(target);
  }
  return BY_EXT[ext(path)] ?? null;
}

/** The views `path` offers, in switch order; one view means no switch is shown. */
export function viewModes(path: string): ViewMode[] {
  const visual = viewerFor(path) !== null;
  const target = metaTarget(path);
  if (target) {
    return visual ? ["visual", "source"] : ["source"];
  }
  if (isUnityYaml(path)) {
    return visual ? ["visual", "structure", "source"] : ["structure", "source"];
  }
  const kind = BY_EXT[ext(path)];
  if (visual && kind && (BINARY.has(kind) || BINARY_MODELS.test(path))) {
    return ["visual"];
  }
  return visual ? ["visual", "source"] : ["source"];
}

/** Viewers that open each side on its own, so their two sides can be two different files. */
const COMPARABLE = new Set<ViewerKind>(["model", "scene", "material", "audio", "video", "pdf", "font"]);

/** What two files must share to be compared side by side; null when `path` can't be. */
export function compareGroup(path: string): string | null {
  if (metaTarget(path)) {
    return null;
  }
  if (isImage(path)) {
    return "image";
  }
  const kind = viewerFor(path);
  if (!kind || !COMPARABLE.has(kind)) {
    return null;
  }
  return kind === "scene" ? "model" : kind;
}

/** Whether `paths` (two or more) open in one viewer, side by side. */
export function canCompare(paths: string[]): boolean {
  const group = paths.length > 1 ? compareGroup(paths[0]) : null;
  return group !== null && paths.every((p) => compareGroup(p) === group);
}

/** The key a remembered view is stored under: one per format (R7: per format). */
export const formatKey = (path: string) => ext(metaTarget(path) ?? path) + (metaTarget(path) ? ".meta" : "");

/** Any file at a version as stored (LFS resolved), on the `gitgud` protocol. */
export function fileUrl(repoId: number, path: string, at: ImageAt, bust = 0, windows?: boolean): string {
  return protocolUrl("file", versionQuery(repoId, path, at, bust), windows);
}
