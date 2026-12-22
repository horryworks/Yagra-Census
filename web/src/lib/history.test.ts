// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { fieldChanges } from './history';

describe('fieldChanges', () => {
  it('lists only the fields that changed, ignoring timestamps', () => {
    const before = { name: 'sw-01', lifecycle: 'active', place_id: null, updated_at: 'a' };
    const after = { name: 'sw-01a', lifecycle: 'active', place_id: 'p', updated_at: 'b' };
    expect(fieldChanges(before, after)).toEqual([
      { field: 'name', before: 'sw-01', after: 'sw-01a' },
      { field: 'place_id', before: null, after: 'p' },
    ]);
  });

  it('lists each custom field that changed, by its key', () => {
    const before = { name: 'sw-01', custom: { cost: 3, old: 'x', same: 'y' } };
    const after = { name: 'sw-01', custom: { cost: 4, added: 'z', same: 'y' } };
    expect(fieldChanges(before, after)).toEqual([
      { field: 'custom', key: 'added', before: null, after: 'z' },
      { field: 'custom', key: 'cost', before: 3, after: 4 },
      { field: 'custom', key: 'old', before: 'x', after: null },
    ]);
    expect(fieldChanges(before, { name: 'sw-01a' })).toEqual([
      { field: 'name', before: 'sw-01', after: 'sw-01a' },
    ]);
  });

  it('lists what a creation set, and nothing it left empty', () => {
    expect(fieldChanges(null, { name: 'sw-01', lifecycle: 'active', place_id: null })).toEqual([
      { field: 'name', before: null, after: 'sw-01' },
      { field: 'lifecycle', before: null, after: 'active' },
    ]);
  });
});
