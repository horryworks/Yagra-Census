// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import en from './locales/en/common.json';
import { NAV, navItemForPath } from './nav';

function lookup(path: string): unknown {
  return path.split('.').reduce<unknown>((o, k) => (o as Record<string, unknown>)?.[k], en);
}

describe('nav', () => {
  it('finds a screen by its exact path, never a drill-down under it', () => {
    expect(navItemForPath('/')?.path).toBe('/');
    expect(navItemForPath('/cis')?.path).toBe('/cis');
    expect(navItemForPath('/cis/')?.path).toBe('/cis');
    expect(navItemForPath('/cis/0190')).toBeUndefined();
    expect(navItemForPath('/nowhere')).toBeUndefined();
  });

  it('every entry and group names a label and a description that exist', () => {
    for (const g of NAV) {
      if (g.labelKey) expect(typeof lookup(g.labelKey)).toBe('string');
      for (const n of g.items) {
        expect(typeof lookup(n.labelKey)).toBe('string');
        expect(typeof lookup(n.descKey)).toBe('string');
      }
    }
  });
});
