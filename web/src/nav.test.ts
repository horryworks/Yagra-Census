// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import en from './locales/en/common.json';
import { NAV, navItemForPath } from './nav';

function lookup(path: string): unknown {
  return path.split('.').reduce<unknown>((o, k) => (o as Record<string, unknown>)?.[k], en);
}

describe('nav', () => {
  it('finds a screen by its path or a path under it, never the root by prefix', () => {
    expect(navItemForPath('/')?.path).toBe('/');
    expect(navItemForPath('/cis')?.path).toBe('/cis');
    expect(navItemForPath('/cis/0190')?.path).toBe('/cis');
    expect(navItemForPath('/nowhere')).toBeUndefined();
  });

  it('every entry names a label and a description that exist', () => {
    for (const n of NAV) {
      expect(typeof lookup(n.labelKey)).toBe('string');
      expect(typeof lookup(n.descKey)).toBe('string');
    }
  });
});
