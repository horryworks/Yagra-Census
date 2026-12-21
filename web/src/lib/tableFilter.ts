// SPDX-License-Identifier: AGPL-3.0-only
// What narrows a browser-held list (ADR-023), as Yagra narrows one: a search box above the table
// that matches any column, and per column a condition from the funnel beside its header — "contains
// this", or with Exclude, "hide what contains this". Pure, so a test can reach it; the controls are
// `components/ui/ListFilter.tsx`.
//
// Matching is on each column's plain text (`Column.text`), case-insensitive. A column without
// `text` takes no funnel and is not searched: a cell that is a control (a select) or a picture has
// no words to match.

export interface ColumnCondition {
  term: string;
  /** Exclude: keep the rows that do NOT contain the term. */
  not: boolean;
}

export type Conditions = Record<string, ColumnCondition>;

export interface FilterState {
  q: string;
  conditions: Conditions;
}

export const EMPTY_FILTER: FilterState = { q: '', conditions: {} };

/** The columns a list can be narrowed by: a key and how to read a row as text. */
export interface TextColumn<T> {
  key: string;
  text?: (row: T) => string | null | undefined;
}

/** A condition narrows the list only while its term has something in it. */
export function isActive(c: ColumnCondition | undefined): c is ColumnCondition {
  return !!c && c.term.trim() !== '';
}

export function isFiltering(f: FilterState): boolean {
  return f.q.trim() !== '' || Object.values(f.conditions).some(isActive);
}

function norm(s: string | null | undefined): string {
  return (s ?? '').toLowerCase();
}

export function applyFilter<T>(rows: readonly T[], columns: readonly TextColumn<T>[], f: FilterState): T[] {
  const readable = columns.filter((c) => c.text);
  const needle = f.q.trim().toLowerCase();
  const conds = readable
    .map((c) => ({ c, cond: f.conditions[c.key] }))
    .filter((x): x is { c: TextColumn<T>; cond: ColumnCondition } => isActive(x.cond))
    .map(({ c, cond }) => ({ read: c.text!, term: cond.term.trim().toLowerCase(), not: cond.not }));
  if (!needle && conds.length === 0) return [...rows];
  return rows.filter(
    (r) =>
      (!needle || readable.some((c) => norm(c.text!(r)).includes(needle))) &&
      conds.every(({ read, term, not }) => norm(read(r)).includes(term) !== not),
  );
}
