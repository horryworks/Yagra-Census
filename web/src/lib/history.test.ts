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

  it('lists what a creation set, and nothing it left empty', () => {
    expect(fieldChanges(null, { name: 'sw-01', lifecycle: 'active', place_id: null })).toEqual([
      { field: 'name', before: null, after: 'sw-01' },
      { field: 'lifecycle', before: null, after: 'active' },
    ]);
  });
});
