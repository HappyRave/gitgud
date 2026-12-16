import type { Level, LfsPlan, Pack, Part, PartialState, PlanFile, SceneShare } from "$lib/api";
import { fileName } from "$lib/text";
import { byName } from "$lib/tree";

/** R18's five colours, in the order they stack in a gauge. */
export const PARTS: Part[] = ["scenes", "always", "kept", "shapes", "cloud"];
export const PART_LABEL: Record<Part, string> = {
  scenes: "Your scenes",
  always: "Always needed",
  kept: "Kept",
  shapes: "Shapes of every model",
  cloud: "In the cloud",
};
export const PART_ABOUT: Record<Part, string> = {
  scenes: "What the scenes you work on use: Build Settings, scenes you added, scenes you edited.",
  always: "What Unity loads anyway: code, DLLs, Resources, Editor, everything outside Assets/.",
  kept: "Packs, folders and files you chose to have whole, and what you changed yourself.",
  shapes: "Every model's mesh, so every prop shows in Unity.",
  cloud: "Not downloaded; comes down when a scene you work on uses it.",
};
export const LEVELS: Level[] = ["lean", "auto", "all"];
export const LEVEL_LABEL: Record<Level, string> = { lean: "Lean", auto: "Auto", all: "All" };

const MESH = /\.(fbx|obj|blend|dae|3ds|dxf|max|ma|mb)$/i;

/** A path's last part without its extension: a scene's or prefab's name. */
export const stem = (path: string) => fileName(path).replace(/\.[^.]+$/, "");

/** A scene's name in a sentence: what follows its last " - " ("Mission Z II 0 - Network" → "Network"). */
export function shortScene(path: string): string {
  const name = stem(path);
  const dash = name.lastIndexOf(" - ");
  return dash < 0 ? name : name.slice(dash + 3);
}

/** A pack's name as people say it; a sandbox keeps its `DEBUG/` parent. */
export function packName(pack: Pack): string {
  const parts = pack.path.split("/");
  return pack.sandbox ? parts.slice(-2).join("/") : parts[parts.length - 1];
}

/** `state` with `pack` set to `level`: All keeps it whole, Lean leaves its meshes in the cloud. */
export function withLevel(state: PartialState, pack: string, level: Level): PartialState {
  return {
    ...state,
    kept: level === "all" ? [...state.kept.filter((k) => k !== pack), pack] : state.kept.filter((k) => k !== pack),
    lean: level === "lean" ? [...state.lean.filter((l) => l !== pack), pack] : state.lean.filter((l) => l !== pack),
  };
}

/** Whether going from `from` to `to` downloads (raising) rather than gives back. */
export const raises = (from: Level, to: Level) => LEVELS.indexOf(to) > LEVELS.indexOf(from);

/** `state` with `scene` followed or not. A scene that was only offered joins the list. */
export function withScene(state: PartialState, scene: string, on: boolean, build = false): PartialState {
  const off = state.off.filter((s) => s !== scene);
  if (!on) {
    return { ...state, off: [...off, scene] };
  }
  const scenes = build || state.scenes.includes(scene) ? state.scenes : [...state.scenes, scene];
  return { ...state, buildScenes: state.buildScenes || build, scenes, off };
}

/** `state` without an added scene at all. */
export const withoutScene = (state: PartialState, scene: string): PartialState => ({
  ...state,
  scenes: state.scenes.filter((s) => s !== scene),
  off: state.off.filter((s) => s !== scene),
});

/** `state` with `path` (a folder or file) kept whole. */
export const withKept = (state: PartialState, path: string): PartialState =>
  state.kept.includes(path) ? state : { ...state, kept: [...state.kept, path] };

/** `state` having seen every pack of `plan`, so none shows as new next time. */
export function withSeen(state: PartialState, plan: LfsPlan): PartialState {
  const seen = plan.packs.map((p) => p.path);
  return seen.every((p) => state.seen.includes(p)) ? state : { ...state, seen };
}

/** Bytes downloaded once everything wanted is here. */
export const wantedBytes = (plan: { total: { bytes: number }; parts: { cloud: { bytes: number } } }) =>
  plan.total.bytes - plan.parts.cloud.bytes;

export interface GaugePiece {
  part: Part | "freeable";
  /** Width in percent of the whole. */
  pct: number;
}

/**
 * A gauge's pieces in the five colours, cloud left empty; what is on disk but no longer wanted
 * shows striped, since "Free" gives it back.
 */
export function gauge(parts: Record<Part, { bytes: number }>, total: number, freeable = 0): GaugePiece[] {
  const t = total || 1;
  const out: GaugePiece[] = PARTS.filter((p) => p !== "cloud" && parts[p].bytes > 0).map((part) => ({
    part,
    pct: (100 * parts[part].bytes) / t,
  }));
  if (freeable > 0) {
    out.push({ part: "freeable", pct: (100 * freeable) / t });
  }
  return out;
}

/** The donut's background: the four downloaded parts around the circle, cloud as the track. */
export function donut(plan: LfsPlan, cloudColor: string): string {
  const t = plan.total.bytes || 1;
  let at = 0;
  const stops: string[] = [];
  for (const part of PARTS) {
    const pct = part === "cloud" ? 100 - at : (100 * plan.parts[part].bytes) / t;
    if (pct <= 0) {
      continue;
    }
    const color = part === "cloud" ? cloudColor : `var(--lfs-${part})`;
    stops.push(`${color} ${at.toFixed(2)}% ${(at + pct).toFixed(2)}%`);
    at += pct;
  }
  return `conic-gradient(${stops.join(", ")})`;
}

/** Names joined as people write them: "A", "A and B", "A, B and 2 more". */
export function names(list: string[]): string {
  if (list.length <= 2) {
    return list.join(" and ");
  }
  return `${list[0]}, ${list[1]} and ${list.length - 2} more`;
}

/** The one line under a pack's gauge: why it is here, or that nothing uses it. */
export function why(pack: Pack, fmt: (bytes: number) => string): string {
  const out: string[] = [];
  if (pack.usedBy.length) {
    const users = pack.usedBy.map(shortScene);
    out.push(`${names(users)} ${users.length === 1 ? "uses" : "use"} ${fmt(pack.parts.scenes.bytes)} of it`);
  }
  if (pack.parts.always.bytes) {
    out.push(`Unity loads ${fmt(pack.parts.always.bytes)} anyway`);
  }
  if (pack.level === "all") {
    out.push("kept whole");
  }
  if (!out.length) {
    const nothing = pack.sandbox ? "Nothing you follow uses it" : "Nothing uses it yet";
    return pack.parts.shapes.bytes ? `${nothing} · its shapes are ${fmt(pack.parts.shapes.bytes)}` : nothing;
  }
  if (pack.parts.shapes.bytes) {
    out.push(`shapes ${fmt(pack.parts.shapes.bytes)}`);
  }
  const line = out.join(" · ");
  return line[0].toUpperCase() + line.slice(1);
}

/** The control's hint: what the next level costs or frees. */
export function levelHint(plan: LfsPlan, index: number, fmt: (bytes: number) => string): string {
  const pack = plan.packs[index];
  const cloud = pack.parts.cloud.bytes;
  if (pack.level === "lean") {
    const meshes = plan.files
      .filter((f) => f.pack === index && f.part === "cloud" && MESH.test(f.path))
      .reduce((n, f) => n + f.bytes, 0);
    return meshes ? `+${fmt(meshes)} for Auto` : cloud ? `+${fmt(cloud)} for All` : "";
  }
  if (pack.level === "auto") {
    if (pack.parts.shapes.bytes > cloud) {
      return `Lean frees ${fmt(pack.parts.shapes.bytes)}`;
    }
    return cloud ? `+${fmt(cloud)} for All` : "";
  }
  return pack.freeable.bytes ? "" : "kept whole";
}

export type Filter = "all" | "partly" | "cloud" | "kept" | "new";
export const FILTER_LABEL: Record<Filter, string> = {
  all: "All",
  partly: "Partly here",
  cloud: "In the cloud",
  kept: "Kept",
  new: "New",
};

export function matchesFilter(pack: Pack, filter: Filter): boolean {
  switch (filter) {
    case "all":
      return true;
    case "partly":
      return pack.onDisk.bytes > 0 && pack.onDisk.bytes < pack.total.bytes;
    case "cloud":
      return pack.onDisk.bytes === 0;
    case "kept":
      return pack.level === "all";
    case "new":
      return pack.new;
  }
}

/** Indexes of the packs matching `filter` and `query` (a pack, prop or file name). */
export function shelf(plan: LfsPlan, filter: Filter, query: string): number[] {
  const q = query.trim().toLowerCase();
  const hit = new Set<number>();
  if (q) {
    for (const f of plan.files) {
      if (f.path.toLowerCase().includes(q)) {
        hit.add(f.pack);
      }
    }
    plan.packs.forEach((p, i) => {
      if (p.path.toLowerCase().includes(q) || p.prefabs.some((x) => x.toLowerCase().includes(q))) {
        hit.add(i);
      }
    });
  }
  return plan.packs.flatMap((p, i) => (matchesFilter(p, filter) && (!q || hit.has(i)) ? [i] : []));
}

export interface TreeNode {
  /** Repo-relative path: a folder's or a file's. */
  path: string;
  name: string;
  folder: boolean;
  bytes: number;
  files: number;
  parts: Record<Part, { bytes: number }>;
  onDiskBytes: number;
}

const noParts = (): Record<Part, { bytes: number }> => ({
  scenes: { bytes: 0 },
  always: { bytes: 0 },
  kept: { bytes: 0 },
  shapes: { bytes: 0 },
  cloud: { bytes: 0 },
});

/** The direct children of folder `base` among `files` (all under it): folders first, then biggest first. */
export function childrenOf(files: PlanFile[], base: string): TreeNode[] {
  const prefix = base === "(top level)" ? "" : `${base}/`;
  const folders = new Map<string, TreeNode>();
  const leaves: TreeNode[] = [];
  for (const f of files) {
    const rest = f.path.slice(prefix.length);
    const slash = rest.indexOf("/");
    const leaf = slash < 0;
    const name = leaf ? rest : rest.slice(0, slash);
    let node = leaf ? undefined : folders.get(name);
    if (!node) {
      node = { path: prefix + name, name, folder: !leaf, bytes: 0, files: 0, parts: noParts(), onDiskBytes: 0 };
      if (leaf) {
        leaves.push(node);
      } else {
        folders.set(name, node);
      }
    }
    node.bytes += f.bytes;
    node.files++;
    node.parts[f.part].bytes += f.bytes;
    node.onDiskBytes += f.onDisk ? f.bytes : 0;
  }
  const big = (a: TreeNode, b: TreeNode) => b.bytes - a.bytes || byName(a.name, b.name);
  return [...[...folders.values()].sort(big), ...leaves.sort(big)];
}

/** `files` inside folder `path`. */
export const under = (files: PlanFile[], path: string) => files.filter((f) => f.path.startsWith(`${path}/`));

/** What "Free" gives back, pack by pack, biggest first. */
export function freeing(plan: LfsPlan): { name: string; bytes: number }[] {
  return plan.packs
    .filter((p) => p.freeable.bytes > 0)
    .map((p) => ({ name: packName(p), bytes: p.freeable.bytes }))
    .sort((a, b) => b.bytes - a.bytes);
}

/**
 * The scenes row: followed and switched-off scenes, then Unity's open ones on offer. Only a
 * partial repo offers, and only a scene that would bring something; the rest aren't shown.
 */
export function sceneChips(plan: LfsPlan): { chips: SceneShare[]; offers: SceneShare[] } {
  const open = (s: SceneShare) => s.open && !s.on && !s.build && !plan.state.scenes.includes(s.path);
  const offered = (s: SceneShare) => open(s) && plan.partial && s.alone.files > 0;
  return { chips: plan.scenes.filter((s) => !open(s)), offers: plan.scenes.filter(offered) };
}
