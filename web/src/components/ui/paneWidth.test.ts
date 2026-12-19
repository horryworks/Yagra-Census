// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import {
  DEFAULT_LEFT_PX,
  HANDLE_PX,
  LEFT_MIN_PX,
  RIGHT_MIN_PX,
  clampLeftWidth,
  maxLeftWidth,
  readStoredWidth,
  resolveLeftWidth,
  widthFromDrag,
  widthFromKey,
  writeStoredWidth,
} from './paneWidth';

describe('paneWidth', () => {
  it('keeps room for the detail pane and never goes below the floor', () => {
    expect(clampLeftWidth(5000, 1000)).toBe(1000 - HANDLE_PX - RIGHT_MIN_PX);
    expect(clampLeftWidth(10, 1000)).toBe(LEFT_MIN_PX);
    // Too narrow for both floors: the tree keeps its floor.
    expect(clampLeftWidth(400, 300)).toBe(LEFT_MIN_PX);
    // Not measured yet: no ceiling.
    expect(clampLeftWidth(900, 0)).toBe(900);
    expect(maxLeftWidth(1000)).toBe(1000 - HANDLE_PX - RIGHT_MIN_PX);
  });

  it('starts from the default and re-clamps a remembered width', () => {
    expect(resolveLeftWidth(null, 1200)).toBe(DEFAULT_LEFT_PX);
    expect(resolveLeftWidth(800, 900)).toBe(900 - HANDLE_PX - RIGHT_MIN_PX);
  });

  it('follows the pointer from where the drag began, and arrows step left and right', () => {
    expect(widthFromDrag(300, 100, 160, 1200)).toBe(360);
    expect(widthFromKey(300, 'ArrowRight', 1200)).toBe(324);
    expect(widthFromKey(300, 'ArrowLeft', 1200)).toBe(276);
    expect(widthFromKey(300, 'Enter', 1200)).toBeNull();
  });

  it('remembers, forgets and survives a broken store', () => {
    const map = new Map<string, string>();
    const store = {
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => void map.set(k, v),
      removeItem: (k: string) => void map.delete(k),
    };
    writeStoredWidth(store, 'w', 420);
    expect(readStoredWidth(store, 'w')).toBe(420);
    writeStoredWidth(store, 'w', null);
    expect(readStoredWidth(store, 'w')).toBeNull();
    map.set('w', 'junk');
    expect(readStoredWidth(store, 'w')).toBeNull();
    const broken = {
      getItem: () => {
        throw new Error('denied');
      },
      setItem: () => {
        throw new Error('denied');
      },
      removeItem: () => {
        throw new Error('denied');
      },
    };
    expect(readStoredWidth(broken, 'w')).toBeNull();
    expect(() => writeStoredWidth(broken, 'w', 1)).not.toThrow();
  });
});
