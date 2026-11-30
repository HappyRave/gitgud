/** One collator for every name sort: `localeCompare` builds one per call, slow over big trees. */
export const byName = new Intl.Collator().compare;

/**
 * The rows of a tree to draw, depth-first: each node, then its children when it is open.
 * `children` gives `null` (or nothing) for a leaf.
 */
export function flattenTree<N>(
  roots: readonly N[],
  children: (node: N) => readonly N[] | null | undefined,
  isOpen: (node: N) => boolean,
): { node: N; depth: number }[] {
  const out: { node: N; depth: number }[] = [];
  const walk = (nodes: readonly N[], depth: number) => {
    for (const node of nodes) {
      out.push({ node, depth });
      const kids = children(node);
      if (kids?.length && isOpen(node)) {
        walk(kids, depth + 1);
      }
    }
  };
  walk(roots, 0);
  return out;
}
