// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import type { Place } from '../services/api';
import { choosable, geoName, placeName } from './places';

const place = (over: Partial<Place>): Place => ({
  id: 'x',
  parent_id: null,
  level: 'state',
  name: 'Tokyo',
  code: 'JP-13',
  site_code: null,
  ci_count: 0,
  ...over,
});

describe('places', () => {
  it('reads a coded place in the person language, else its stored name', () => {
    const tokyo = place({ names: { ja: '東京都' } });
    expect(placeName(tokyo, 'ja-JP')).toBe('東京都');
    expect(placeName(tokyo, 'en')).toBe('Tokyo');
    expect(placeName(place({ level: 'site', name: 'HQ', code: null }), 'ja')).toBe('HQ');
  });

  it('falls back to English where the list has no Japanese name', () => {
    expect(geoName({ code: 'XK', en: 'Kosovo' }, 'ja')).toBe('Kosovo');
  });

  it('offers only codes not already in the tree, sorted by the shown name', () => {
    const list = [
      { code: 'US', en: 'United States', ja: '米国' },
      { code: 'JP', en: 'Japan', ja: '日本' },
      { code: 'DE', en: 'Germany', ja: 'ドイツ' },
    ];
    const tree = [place({ level: 'country', code: 'JP', name: 'Japan' })];
    expect(choosable(list, tree, 'en').map((e) => e.code)).toEqual(['DE', 'US']);
  });
});
