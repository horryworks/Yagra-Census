// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { subtree, treeRows } from './treeRows';

const n = (id: string, parent_id: string | null = null) => ({ id, parent_id });

describe('treeRows', () => {
  it('draws each node after its parent, at its depth, keeping sibling order', () => {
    const rows = treeRows([n('b', 'a'), n('a'), n('c', 'a'), n('d', 'b'), n('e')]);
    expect(rows.map((r) => `${r.node.id}${r.depth}`)).toEqual(['a0', 'b1', 'd2', 'c1', 'e0']);
  });

  it('draws an orphan and a loop at the top level instead of losing them', () => {
    const rows = treeRows([n('x', 'gone'), n('p', 'q'), n('q', 'p')]);
    expect(rows.map((r) => r.node.id).sort()).toEqual(['p', 'q', 'x']);
  });

  it('finds a subtree', () => {
    const nodes = [n('a'), n('b', 'a'), n('c', 'b'), n('d')];
    expect([...subtree(nodes, 'a')].sort()).toEqual(['a', 'b', 'c']);
  });
});
