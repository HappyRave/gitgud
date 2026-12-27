import type { JobKind, Moved, RepoTraffic } from "$lib/api";

const NOTHING: Moved = { down: 0, up: 0 };

/** The same for one folder however its path is written. */
export const rootKey = (root: string) => root.replaceAll("\\", "/").replace(/\/+$/, "").toLowerCase();

export const sumMoved = (m: Moved) => m.down + m.up;

const add = (a: Moved, b: Moved): Moved => ({ down: a.down + b.down, up: a.up + b.up });

/** What gitgud moved for the repo at `root`. */
export function trafficOf(traffic: RepoTraffic[], root: string): RepoTraffic {
  const key = rootKey(root);
  return traffic.find((t) => t.root !== null && rootKey(t.root) === key) ?? { root, today: NOTHING, month: NOTHING, most: null };
}

/** What gitgud moved for every repo, its own updates included. */
export function totalTraffic(traffic: RepoTraffic[]): Pick<RepoTraffic, "today" | "month"> {
  return {
    today: traffic.reduce((sum, t) => add(sum, t.today), NOTHING),
    month: traffic.reduce((sum, t) => add(sum, t.month), NOTHING),
  };
}

/** How the panel names what moved the most. */
export const KIND_NAME: Record<JobKind, string> = {
  fetch: "fetches",
  pull: "pulls",
  push: "pushes",
  lfs: "LFS files",
  clone: "the clone",
  write: "other git work",
  maintenance: "maintenance",
  update: "gitgud's updates",
};
