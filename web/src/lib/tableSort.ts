// SPDX-License-Identifier: AGPL-3.0-only
// Column sorting for a browser-held list (ADR-023), as Yagra sorts one (Yagra ADR-228): a press on
// a header goes ascending → descending → the list's own order. Pure, so a test can reach it; the
// header button is `DataTable.tsx`, the state is `useListFilter`.
//
// Only a list whose every row is in the browser is sorted here. A list read page by page from the
// server ("Load more", the audit log) would sort a prefix and present it as the order, so it takes
// no sort, exactly as it takes no funnels.

export type SortDir = 'asc' | 'desc';

export interface SortState {
  /** The column key sorted on; '' when the list is in its own order. */
  by: string;
  dir: SortDir;
}

/** The list's own order: no header marked. */
export const UNSORTED: SortState = { by: '', dir: 'asc' };

/** The sort after a press on `key`: a new column starts ascending; the sorted one goes on to
 *  descending, then back to the list's own order. */
export function nextSort(current: SortState, key: string): SortState {
  if (current.by !== key) return { by: key, dir: 'asc' };
  if (current.dir === 'asc') return { by: key, dir: 'desc' };
  return UNSORTED;
}

export type SortValue = string | number | null | undefined;

/** How to read one column's value for ordering, by column key. */
export type SortValues<T> = Record<string, (row: T) => SortValue>;

/** Built once: `localeCompare` with options makes a collator on every call. Numeric, so `sw-2`
 *  comes before `sw-10`. */
const COLLATOR = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

/** A value with nothing in it: no value, an empty string, or the '—' a cell draws for one. */
function missing(v: SortValue): boolean {
  return v === null || v === undefined || v === '' || v === '—';
}

/**
 * A sorted copy of `rows` (never in place: the array is usually what another part is drawing).
 *
 * - An empty value goes last in both directions, so turning the order round shows the other end of
 *   the data, not a screen of blanks.
 * - Numbers compare as numbers; text with the collator, so Japanese sorts by its own collation.
 * - Equal rows keep the order they came in, so a re-sort does not shuffle them.
 */
export function sortRows<T>(rows: readonly T[], sort: SortState, values: SortValues<T>): T[] {
  const value = values[sort.by];
  if (!value) return [...rows];
  const sign = sort.dir === 'asc' ? 1 : -1;
  return rows
    .map((row, index) => ({ row, index, v: value(row) }))
    .sort((a, b) => {
      const am = missing(a.v);
      const bm = missing(b.v);
      if (am || bm) return am && bm ? a.index - b.index : am ? 1 : -1;
      const cmp =
        typeof a.v === 'number' && typeof b.v === 'number' ? a.v - b.v : COLLATOR.compare(String(a.v), String(b.v));
      return cmp === 0 ? a.index - b.index : cmp * sign;
    })
    .map((x) => x.row);
}
