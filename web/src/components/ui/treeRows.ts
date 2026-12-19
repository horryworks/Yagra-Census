// SPDX-License-Identifier: AGPL-3.0-only
// The rows of a tree in drawing order: each node after its parent, at its depth. A node whose
// parent is missing (or that would close a loop) is drawn at the top level rather than lost.

export interface TreeNode {
  id: string;
  parent_id: string | null;
}

export function treeRows<T extends TreeNode>(nodes: T[]): { node: T; depth: number }[] {
  const ids = new Set(nodes.map((n) => n.id));
  const children = new Map<string | null, T[]>();
  for (const n of nodes) {
    const parent = n.parent_id && ids.has(n.parent_id) ? n.parent_id : null;
    children.set(parent, [...(children.get(parent) ?? []), n]);
  }
  const out: { node: T; depth: number }[] = [];
  const seen = new Set<string>();
  const walk = (parent: string | null, depth: number) => {
    for (const n of children.get(parent) ?? []) {
      if (seen.has(n.id)) continue;
      seen.add(n.id);
      out.push({ node: n, depth });
      walk(n.id, depth + 1);
    }
  };
  walk(null, 0);
  // Nodes caught in a loop never hang off the top level: draw them there instead of losing them.
  for (const n of nodes) {
    if (!seen.has(n.id)) {
      seen.add(n.id);
      out.push({ node: n, depth: 0 });
      walk(n.id, 1);
    }
  }
  return out;
}

/** The ids under `id`, itself included. */
export function subtree<T extends TreeNode>(nodes: T[], id: string): Set<string> {
  const out = new Set([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const n of nodes) {
      if (n.parent_id && out.has(n.parent_id) && !out.has(n.id)) {
        out.add(n.id);
        grew = true;
      }
    }
  }
  return out;
}
