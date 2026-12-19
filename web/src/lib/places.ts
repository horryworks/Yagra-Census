// SPDX-License-Identifier: AGPL-3.0-only
// How a place and a list entry read in the person's language (ADR-013): a country's or state's
// name comes from the bundled list, in English and, where the list has it, Japanese. A place a
// person named reads in English or, when chosen and present, in its local language (ADR-015).

import type { GeoEntry, Place, TimeZone } from '../services/api';
import type { NameMode } from './nameMode';

/** The language part of an i18next language ("ja-JP" → "ja"). */
function base(lang: string): string {
  return lang.split('-')[0];
}

export function placeName(
  p: Pick<Place, 'name' | 'names'> & { name_local?: string | null },
  lang: string,
  mode: NameMode = 'en',
): string {
  const coded = p.names?.[base(lang)];
  if (coded) return coded;
  return mode === 'local' && p.name_local ? p.name_local : p.name;
}

/** The ISO code of the country a place sits in (itself or above it), or null. */
export function countryOf(places: Place[], id: string | null | undefined): string | null {
  const byId = new Map(places.map((p) => [p.id, p]));
  const seen = new Set<string>();
  let at = id ? byId.get(id) : undefined;
  while (at && !seen.has(at.id)) {
    if (at.level === 'country') return at.code;
    seen.add(at.id);
    at = at.parent_id ? byId.get(at.parent_id) : undefined;
  }
  return null;
}

/** The zones to offer a site in `country`: that country's first, then the rest, each by name. */
export function zonesFor(zones: TimeZone[], country: string | null): { near: TimeZone[]; rest: TimeZone[] } {
  const byName = (a: TimeZone, b: TimeZone) => a.zone.localeCompare(b.zone);
  return {
    near: zones.filter((z) => country !== null && z.country === country).sort(byName),
    rest: zones.filter((z) => country === null || z.country !== country).sort(byName),
  };
}

/**
 * The zone's offset from UTC at `at`, as "UTC+09:00". Daylight saving moves it, so it is the
 * offset now, not a fixed property of the zone. Null for a name the browser does not know.
 */
export function utcOffset(zone: string, at: Date = new Date()): string | null {
  try {
    const part = new Intl.DateTimeFormat('en', { timeZone: zone, timeZoneName: 'longOffset' })
      .formatToParts(at)
      .find((p) => p.type === 'timeZoneName')?.value;
    if (!part) return null;
    // "GMT" alone is the zero offset; otherwise "GMT+09:00".
    return part === 'GMT' ? 'UTC+00:00' : part.replace('GMT', 'UTC');
  } catch {
    return null;
  }
}

/** A zone as a person reads it in a list: its name, then its offset now. */
export function zoneLabel(zone: string, at: Date = new Date()): string {
  const offset = utcOffset(zone, at);
  return offset ? `${zone} (${offset})` : zone;
}

/** The point on Google Maps, opened in the person's browser (Census itself fetches nothing). */
export function mapUrl(latitude: number, longitude: number): string {
  return `https://www.google.com/maps/search/?api=1&query=${latitude}%2C${longitude}`;
}

export function geoName(e: GeoEntry, lang: string): string {
  return base(lang) === 'ja' ? (e.ja ?? e.en) : e.en;
}

/** The list, minus the codes already in the tree, sorted by name in the person's language. */
export function choosable(list: GeoEntry[], places: Place[], lang: string): GeoEntry[] {
  const used = new Set(places.map((p) => p.code).filter(Boolean));
  return list
    .filter((e) => !used.has(e.code))
    .sort((a, b) => geoName(a, lang).localeCompare(geoName(b, lang), lang));
}
