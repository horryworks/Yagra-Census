// SPDX-License-Identifier: AGPL-3.0-only
// A tree to pick one node from (places, services): every node drawn, indented under its parent,
// the selected one marked. The order of `nodes` among siblings is kept.

import type { ReactNode } from 'react';
import { treeRows, type TreeNode } from './treeRows';
import './TreeList.css';

export function TreeList<T extends TreeNode>({
  label,
  nodes,
  selected,
  onSelect,
  render,
}: {
  label: string;
  nodes: T[];
  selected: string | null;
  onSelect: (id: string) => void;
  /** The row's content; the tree draws the indent and the selection. */
  render: (node: T) => ReactNode;
}) {
  return (
    <div role="tree" aria-label={label} className="tree">
      {treeRows(nodes).map(({ node, depth }) => (
        <button
          key={node.id}
          type="button"
          role="treeitem"
          aria-selected={node.id === selected}
          className="tree-row"
          style={{ paddingLeft: `calc(var(--space-2) + ${depth} * var(--space-4))` }}
          onClick={() => onSelect(node.id)}
        >
          {render(node)}
        </button>
      ))}
    </div>
  );
}
