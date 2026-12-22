// SPDX-License-Identifier: AGPL-3.0-only
// A tree to pick one node from (places, services): each node indented under its parent, the
// selected one marked. A node with children has a ▶ that folds it away and back, as in Yagra's
// Node tree; the arrow keys do the same on the focused row (→ opens, ← closes). Everything starts
// open, and the folded branches are remembered per tree in this browser. The order of `nodes`
// among siblings is kept. What is shown is decided in `treeCollapse.ts`.

import { useEffect, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { localStore } from '../../lib/browserStorage';
import { readClosed, reveal, visibleRows, writeClosed } from './treeCollapse';
import type { TreeNode } from './treeRows';
import './TreeList.css';

const storage = localStore();

export function TreeList<T extends TreeNode>({
  label,
  nodes,
  selected,
  onSelect,
  render,
  storageKey,
}: {
  label: string;
  nodes: T[];
  selected: string | null;
  onSelect: (id: string) => void;
  /** The row's content; the tree draws the indent, the ▶ and the selection. */
  render: (node: T) => ReactNode;
  /** Where the folded branches are remembered, e.g. `census.sites.treeClosed`. */
  storageKey: string;
}) {
  const { t } = useTranslation();
  const [closed, setClosed] = useState<ReadonlySet<string>>(() => readClosed(storage, storageKey));
  const rows = visibleRows(nodes, closed);
  // A flat list (no node has children) draws no ▶ column at all.
  const branches = rows.some((r) => r.branch) || closed.size > 0;

  const keep = (next: ReadonlySet<string>) => {
    setClosed(next);
    writeClosed(storage, storageKey, next);
  };

  const toggle = (id: string, open: boolean) => {
    const next = new Set(closed);
    if (open) next.add(id);
    else next.delete(id);
    keep(next);
  };

  // A node picked from elsewhere (the URL, a link) is shown: the branches above it open. Only when
  // the selection changes, so closing the branch above the selected node is left alone.
  useEffect(() => {
    if (!selected) return;
    setClosed((c) => {
      const next = reveal(nodes, c, selected);
      if (next !== c) writeClosed(storage, storageKey, next);
      return next;
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- on a new selection only, see above
  }, [selected, nodes.length]);

  return (
    <div role="tree" aria-label={label} className="tree">
      {rows.map(({ node, depth, branch, open }) => (
        <div
          key={node.id}
          role="treeitem"
          tabIndex={0}
          aria-level={depth + 1}
          aria-selected={node.id === selected}
          aria-expanded={branch ? open : undefined}
          className="tree-row"
          style={{ paddingLeft: `calc(var(--space-2) + ${depth} * var(--space-4))` }}
          onClick={() => onSelect(node.id)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault();
              onSelect(node.id);
            } else if (branch && ((e.key === 'ArrowRight' && !open) || (e.key === 'ArrowLeft' && open))) {
              e.preventDefault();
              toggle(node.id, open);
            }
          }}
        >
          {branches &&
            (branch ? (
              <button
                type="button"
                tabIndex={-1}
                className={`tree-twisty${open ? ' open' : ''}`}
                aria-label={open ? t('tree.collapse') : t('tree.expand')}
                onClick={(e) => {
                  e.stopPropagation();
                  toggle(node.id, open);
                }}
              >
                ▶
              </button>
            ) : (
              <span className="tree-twisty" aria-hidden="true" />
            ))}
          {render(node)}
        </div>
      ))}
    </div>
  );
}
