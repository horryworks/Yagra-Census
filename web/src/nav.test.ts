// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import en from './locales/en/common.json';
import { KIND_LIST, NAV, SECTIONS, navItemForPath, sectionForPath } from './nav';

function lookup(path: string): unknown {
  return path.split('.').reduce<unknown>((o, k) => (o as Record<string, unknown>)?.[k], en);
}

describe('nav', () => {
  it('finds a screen by its exact path, never a drill-down under it', () => {
    expect(navItemForPath('/')?.path).toBe('/');
    expect(navItemForPath('/contracts')?.path).toBe('/contracts');
    expect(navItemForPath('/contracts/')?.path).toBe('/contracts');
    expect(navItemForPath('/contracts/0190')).toBeUndefined();
    expect(navItemForPath('/nowhere')).toBeUndefined();
  });

  it('puts a part and a drill-down in their section, and Overview owns / alone', () => {
    expect(sectionForPath('/devices/pcs')?.id).toBe('devices');
    expect(sectionForPath('/certificates/domains')?.id).toBe('certificates');
    expect(sectionForPath('/contracts/0190')?.id).toBe('contracts');
    expect(sectionForPath('/')?.id).toBe('home');
    expect(sectionForPath('/cis/0190')).toBeUndefined();
    expect(sectionForPath('/settings/users')).toBeUndefined();
  });

  it('names no path twice', () => {
    const paths = SECTIONS.flatMap((s) => s.items.map((i) => i.path));
    expect(new Set(paths).size).toBe(paths.length);
  });

  it('every group, section and part names a label and a description that exist', () => {
    for (const g of NAV) {
      if (g.labelKey) expect(typeof lookup(g.labelKey)).toBe('string');
      for (const s of g.sections) {
        expect(typeof lookup(s.labelKey)).toBe('string');
        for (const n of s.items) {
          expect(typeof lookup(n.labelKey)).toBe('string');
          expect(typeof lookup(n.descKey)).toBe('string');
        }
      }
    }
  });

  it('every kind has a list to go back to, and that list is in the menu', () => {
    const paths = new Set(SECTIONS.flatMap((s) => s.items.map((i) => i.path)));
    for (const kind of Object.keys(en.kinds)) {
      expect(KIND_LIST[kind], kind).toBeDefined();
      expect(paths.has(KIND_LIST[kind]), kind).toBe(true);
    }
  });
});
