// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { pickName, readNameMode, setNameMode } from './nameMode';

describe('nameMode', () => {
  it('picks the local name only when chosen and present', () => {
    expect(pickName('Tokyo HQ', '東京本社', 'local')).toBe('東京本社');
    expect(pickName('Tokyo HQ', '東京本社', 'en')).toBe('Tokyo HQ');
    expect(pickName('Tokyo HQ', null, 'local')).toBe('Tokyo HQ');
    expect(pickName(null, null, 'local')).toBeNull();
  });

  it('remembers the choice and reads anything else as English', () => {
    const map = new Map<string, string>();
    const store = { getItem: (k: string) => map.get(k) ?? null, setItem: (k: string, v: string) => void map.set(k, v) };
    expect(readNameMode(store)).toBe('en');
    setNameMode('local', store);
    expect(readNameMode(store)).toBe('local');
    map.set('census.names', 'klingon');
    expect(readNameMode(store)).toBe('en');
    const broken = {
      getItem: () => {
        throw new Error('denied');
      },
    };
    expect(readNameMode(broken)).toBe('en');
  });
});
