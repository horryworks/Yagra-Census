// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { ancestors, readClosed, reveal, visibleRows, writeClosed } from './treeCollapse';

const n = (id: string, parent_id: string | null = null) => ({ id, parent_id });
// a ─ b ─ c
//   └ d
// e
const nodes = [n('a'), n('b', 'a'), n('c', 'b'), n('d', 'a'), n('e')];
const shown = (closed: string[]) =>
  visibleRows(nodes, new Set(closed)).map((r) => `${r.node.id}${r.branch ? (r.open ? '-' : '+') : ''}`);

describe('treeCollapse', () => {
  it('starts with everything open and marks only the branches', () => {
    expect(shown([])).toEqual(['a-', 'b-', 'c', 'd', 'e']);
  });

  it('hides everything under a closed branch, and nothing else', () => {
    expect(shown(['b'])).toEqual(['a-', 'b+', 'd', 'e']);
    expect(shown(['a'])).toEqual(['a+', 'e']);
    // A closed leaf has nothing to hide.
    expect(shown(['e'])).toEqual(['a-', 'b-', 'c', 'd', 'e']);
  });

  it('opens the branches above a node to bring it into view', () => {
    expect(ancestors(nodes, 'c')).toEqual(['b', 'a']);
    const closed = new Set(['a', 'b', 'e']);
    expect([...reveal(nodes, closed, 'c')]).toEqual(['e']);
    expect(reveal(nodes, closed, 'e')).toBe(closed);
    // A loop does not hang the walk.
    expect(ancestors([n('p', 'q'), n('q', 'p')], 'p')).toEqual(['q']);
  });

  it('remembers the closed branches and survives a broken store', () => {
    const map = new Map<string, string>();
    const store = { getItem: (k: string) => map.get(k) ?? null, setItem: (k: string, v: string) => void map.set(k, v) };
    writeClosed(store, 't', new Set(['a', 'b']));
    expect([...readClosed(store, 't')]).toEqual(['a', 'b']);
    map.set('t', '{not json');
    expect(readClosed(store, 't').size).toBe(0);
    map.set('t', '[1, "x"]');
    expect([...readClosed(store, 't')]).toEqual(['x']);
    const broken = {
      getItem: () => {
        throw new Error('denied');
      },
      setItem: () => {
        throw new Error('denied');
      },
    };
    expect(readClosed(broken, 't').size).toBe(0);
    expect(() => writeClosed(broken, 't', new Set(['a']))).not.toThrow();
  });
});
