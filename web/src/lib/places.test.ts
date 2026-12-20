// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import type { Place } from '../services/api';
import { choosable, countryOf, geoName, mapUrl, placeName, utcOffset, zoneLabel, zonesFor } from './places';

const place = (over: Partial<Place>): Place => ({
  id: 'x',
  parent_id: null,
  level: 'state',
  name: 'Tokyo',
  code: 'JP-13',
  site_code: null,
  ci_count: 0,
  name_local: null,
  time_zone: null,
  latitude: null,
  longitude: null,
  postal_code: null,
  address: null,
  address_local: null,
  status: 'active',
  source: null,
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

  it('reads a named place in the local language only when chosen and present', () => {
    const hq = place({ level: 'site', name: 'Tokyo HQ', code: null, name_local: '東京本社' });
    expect(placeName(hq, 'en', 'local')).toBe('東京本社');
    expect(placeName(hq, 'ja', 'en')).toBe('Tokyo HQ');
    expect(placeName({ ...hq, name_local: null }, 'en', 'local')).toBe('Tokyo HQ');
    // A country follows the screen language, whatever the choice.
    expect(placeName(place({ names: { ja: '東京都' } }), 'ja', 'en')).toBe('東京都');
  });

  it('finds the country above a place and offers its zones first', () => {
    const tree = [
      place({ id: 'jp', level: 'country', code: 'JP', name: 'Japan' }),
      place({ id: 'tk', level: 'state', code: 'JP-13', parent_id: 'jp' }),
      place({ id: 'hq', level: 'site', code: null, parent_id: 'tk' }),
    ];
    expect(countryOf(tree, 'hq')).toBe('JP');
    expect(countryOf(tree, null)).toBeNull();
    const zones = [{ zone: 'UTC' }, { zone: 'Asia/Tokyo', country: 'JP' }, { zone: 'America/New_York', country: 'US' }];
    const { near, rest } = zonesFor(zones, 'JP');
    expect(near.map((z) => z.zone)).toEqual(['Asia/Tokyo']);
    expect(rest.map((z) => z.zone)).toEqual(['America/New_York', 'UTC']);
  });
});

describe('utcOffset', () => {
  const winter = new Date('2026-01-15T12:00:00Z');
  const summer = new Date('2026-07-15T12:00:00Z');

  it('reads the offset from UTC, with minutes', () => {
    expect(utcOffset('Asia/Tokyo', winter)).toBe('UTC+09:00');
    expect(utcOffset('Asia/Kolkata', winter)).toBe('UTC+05:30');
    expect(utcOffset('America/St_Johns', winter)).toBe('UTC-03:30');
    expect(utcOffset('UTC', winter)).toBe('UTC+00:00');
  });

  it('follows daylight saving', () => {
    expect(utcOffset('Europe/London', winter)).toBe('UTC+00:00');
    expect(utcOffset('Europe/London', summer)).toBe('UTC+01:00');
  });

  it('gives nothing for a name it does not know', () => {
    expect(utcOffset('Nowhere/Atlantis', winter)).toBeNull();
    expect(zoneLabel('Nowhere/Atlantis', winter)).toBe('Nowhere/Atlantis');
  });

  it('labels a zone with its offset', () => {
    expect(zoneLabel('Asia/Tokyo', winter)).toBe('Asia/Tokyo (UTC+09:00)');
  });
});

describe('mapUrl', () => {
  it('points Google Maps at the coordinates', () => {
    expect(mapUrl(35.68, 139.76)).toBe('https://www.google.com/maps/search/?api=1&query=35.68%2C139.76');
    expect(mapUrl(-33.9, -70.65)).toBe('https://www.google.com/maps/search/?api=1&query=-33.9%2C-70.65');
  });
});
