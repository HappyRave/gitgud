import type { Branch, Remote } from "$lib/api";
import { pushTo } from "$lib/util";
import { byName, flattenTree } from "$lib/tree";

export type Node<B = Branch> =
  /** `count`: the branches inside, at any depth. */
  | { kind: "folder"; name: string; path: string; count: number; children: Node<B>[] }
  | { kind: "branch"; name: string; branch: B };

/**
 * Branches grouped into folders by `/` (`feature/login` → `feature/` › `login`).
 * Each level lists plain branches first, then folders, both by name (R1-A mock).
 */
export function branchTree<B extends { name: string }>(branches: B[]): Node<B>[] {
  return level(branches.map((b) => ({ rest: b.name.split("/"), branch: b })), "");
}

function level<B>(items: { rest: string[]; branch: B }[], prefix: string): Node<B>[] {
  const leaves: Extract<Node<B>, { kind: "branch" }>[] = [];
  const folders = new Map<string, { rest: string[]; branch: B }[]>();
  for (const item of items) {
    const [head, ...tail] = item.rest;
    if (tail.length === 0) {
      leaves.push({ kind: "branch", name: head, branch: item.branch });
    } else {
      pushTo(folders, head, { rest: tail, branch: item.branch });
    }
  }
  leaves.sort((a, b) => byName(a.name, b.name));
  const folderNodes: Node<B>[] = [...folders.entries()]
    .sort(([a], [b]) => byName(a, b))
    .map(([name, children]) => ({
      kind: "folder" as const,
      name,
      path: `${prefix}${name}/`,
      count: children.length,
      children: level(children, `${prefix}${name}/`),
    }));
  return [...leaves, ...folderNodes];
}

/** The rows to draw, depth-first, skipping the inside of collapsed folders. */
export function visibleRows<B>(nodes: Node<B>[], collapsed: ReadonlySet<string>): { node: Node<B>; depth: number }[] {
  return flattenTree(
    nodes,
    (n) => (n.kind === "folder" ? n.children : null),
    (n) => n.kind === "folder" && !collapsed.has(n.path),
  );
}

/** A remote's branches past this many start with their folders folded. */
const REMOTE_OPEN_MAX = 30;

export type RemoteRow =
  | { kind: "remote"; key: string; remote: string; count: number; open: boolean }
  | { kind: "folder"; key: string; remote: string; name: string; path: string; count: number; depth: number; open: boolean }
  /** `name` is the whole `origin/feature/x`, `label` its last part. */
  | { kind: "branch"; key: string; remote: string; name: string; label: string; depth: number };

/**
 * The remotes, those in `open` with their branches in folders. `flipped` holds the keys of the
 * folders opened or folded by hand.
 */
export function remoteTreeRows(remotes: Remote[], open: ReadonlySet<string>, flipped: ReadonlySet<string>): RemoteRow[] {
  return remotes.flatMap(({ name: remote, branches }) => {
    const isOpen = open.has(remote);
    const head: RemoteRow = { kind: "remote", key: `remote ${remote}`, remote, count: branches.length, open: isOpen };
    if (!isOpen) {
      return [head];
    }
    const key = (path: string) => `folder ${remote}/${path}`;
    const start = branches.length <= REMOTE_OPEN_MAX;
    const folderOpen = (path: string) => start !== flipped.has(key(path));
    const tree = branchTree(branches.map((full) => ({ name: full.slice(remote.length + 1), full })));
    const rows = flattenTree(
      tree,
      (n) => (n.kind === "folder" ? n.children : null),
      (n) => n.kind === "folder" && folderOpen(n.path),
    ).map(({ node, depth }): RemoteRow => {
      if (node.kind === "branch") {
        return { kind: "branch", key: node.branch.full, remote, name: node.branch.full, label: node.name, depth: depth + 1 };
      }
      const { name, path, count } = node;
      return { kind: "folder", key: key(path), remote, name, path, count, depth: depth + 1, open: folderOpen(path) };
    });
    return [head, ...rows];
  });
}

/** "↑2 ↓1", or "" when level with the upstream or there is none. */
export function aheadBehind(b: Branch): string {
  return [b.ahead ? `↑${b.ahead}` : "", b.behind ? `↓${b.behind}` : ""].filter(Boolean).join(" ");
}
