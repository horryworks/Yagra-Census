// SPDX-License-Identifier: AGPL-3.0-only
// How a place and a list entry read in the person's language (ADR-013): a country's or state's
// name comes from the bundled list, in English and, where the list has it, Japanese.

import type { GeoEntry, Place } from '../services/api';

/** The language part of an i18next language ("ja-JP" → "ja"). */
function base(lang: string): string {
  return lang.split('-')[0];
}

export function placeName(p: Pick<Place, 'name' | 'names'>, lang: string): string {
  return p.names?.[base(lang)] ?? p.name;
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
