// SPDX-License-Identifier: AGPL-3.0-only
// Which branches of a TreeList are folded away, and what that leaves on screen. Everything starts
// open; the tree keeps the set of branches a person closed, so a branch added later shows open.
// The set is remembered per tree in this browser, as in Yagra's Node tree (Yagra ADR-154).

import { treeRows, type TreeNode } from './treeRows';

export interface VisibleRow<T> {
  node: T;
  depth: number;
  /** Whether the node has children at all (it gets a ▶). */
  branch: boolean;
  open: boolean;
}

/** The rows to draw: every row of the tree except those under a closed branch. */
export function visibleRows<T extends TreeNode>(nodes: T[], closed: ReadonlySet<string>): VisibleRow<T>[] {
  const parents = new Set(nodes.map((n) => n.parent_id).filter((p): p is string => p !== null));
  const out: VisibleRow<T>[] = [];
  // Depth of the closed branch whose rows are being skipped, if any.
  let hideBelow: number | null = null;
  for (const { node, depth } of treeRows(nodes)) {
    if (hideBelow !== null && depth > hideBelow) continue;
    hideBelow = null;
    const branch = parents.has(node.id);
    const open = !closed.has(node.id);
    out.push({ node, depth, branch, open });
    if (branch && !open) hideBelow = depth;
  }
  return out;
}

/** The ids above `id`, nearest first. Stops on a loop. */
export function ancestors<T extends TreeNode>(nodes: T[], id: string): string[] {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const out: string[] = [];
  let at = byId.get(id)?.parent_id ?? null;
  while (at && byId.has(at) && !out.includes(at) && at !== id) {
    out.push(at);
    at = byId.get(at)?.parent_id ?? null;
  }
  return out;
}

/** `closed` with the branches above `id` opened, or `closed` itself when none was shut. */
export function reveal<T extends TreeNode>(nodes: T[], closed: ReadonlySet<string>, id: string): ReadonlySet<string> {
  const shut = ancestors(nodes, id).filter((a) => closed.has(a));
  if (shut.length === 0) return closed;
  const next = new Set(closed);
  for (const a of shut) next.delete(a);
  return next;
}

/** The closed branches this browser remembers under `key`. Anything unreadable counts as none. */
export function readClosed(storage: Pick<Storage, 'getItem'> | undefined, key: string): Set<string> {
  try {
    const raw = storage?.getItem(key);
    const list: unknown = raw ? JSON.parse(raw) : [];
    return new Set(Array.isArray(list) ? list.filter((x): x is string => typeof x === 'string') : []);
  } catch {
    return new Set();
  }
}

/** Remember the closed branches under `key`. Storage may be refused; then it is not remembered. */
export function writeClosed(
  storage: Pick<Storage, 'setItem'> | undefined,
  key: string,
  closed: ReadonlySet<string>,
): void {
  try {
    storage?.setItem(key, JSON.stringify([...closed]));
  } catch {
    // Private mode or a full quota.
  }
}
