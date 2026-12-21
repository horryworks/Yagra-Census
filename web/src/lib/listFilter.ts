// SPDX-License-Identifier: AGPL-3.0-only
// The state of a narrowed list (ADR-023): the hook a screen calls, and what the controls in
// `components/ui/ListFilter.tsx` and `FilteredTable.tsx` read from it. The matching itself is
// `tableFilter.ts`.

import { createElement, useMemo, useState, type ReactNode } from 'react';
import { Button } from '../components/ui/Button';
import type { Column } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { applyFilter, EMPTY_FILTER, isFiltering, type ColumnCondition, type FilterState } from './tableFilter';
import { nextSort, sortRows, UNSORTED, type SortState, type SortValues } from './tableSort';

/** What `DataTable` needs to draw the funnels and the sort buttons. */
export interface TableFilterBinding {
  conditions: Record<string, ColumnCondition>;
  onChange: (key: string, next: ColumnCondition) => void;
  sort: SortState;
  /** A press on a column's header. */
  onSort: (key: string) => void;
}

export interface ListFilter<T> {
  state: FilterState;
  rows: T[];
  total: number;
  filtering: boolean;
  sort: SortState;
  setQ: (q: string) => void;
  clearAll: () => void;
  table: TableFilterBinding;
  /** The column names the chips print, by key. */
  labels: Record<string, string>;
  setCondition: (key: string, next: ColumnCondition) => void;
}

/** A column's name as plain text: the chips and the funnel's accessible name need a string. */
export function columnLabel<T>(c: Column<T>): string {
  return c.label ?? (typeof c.header === 'string' ? c.header : c.key);
}

/** What each column orders by: its `sortValue`, or else the text it is searched by. A column with
 *  neither is not sortable. */
export function sortValues<T>(columns: Column<T>[]): SortValues<T> {
  const out: SortValues<T> = {};
  for (const c of columns) {
    const v = c.sortValue ?? c.text;
    if (v) out[c.key] = v;
  }
  return out;
}

export function useListFilter<T>(columns: Column<T>[], rows: readonly T[]): ListFilter<T> {
  const [state, setState] = useState<FilterState>(EMPTY_FILTER);
  const [sort, setSort] = useState<SortState>(UNSORTED);
  const values = useMemo(() => sortValues(columns), [columns]);
  // "Clear all filters" keeps the order: a sort hides no row, so it is not a filter.
  const shown = useMemo(
    () => sortRows(applyFilter(rows, columns, state), sort, values),
    [rows, columns, state, sort, values],
  );
  const setCondition = (key: string, next: ColumnCondition) =>
    setState((s) => ({ ...s, conditions: { ...s.conditions, [key]: next } }));
  return {
    state,
    rows: shown,
    total: rows.length,
    filtering: isFiltering(state),
    sort,
    setQ: (q) => setState((s) => ({ ...s, q })),
    clearAll: () => setState(EMPTY_FILTER),
    table: {
      conditions: state.conditions,
      onChange: setCondition,
      sort,
      onSort: (key) => setSort((s) => nextSort(s, key)),
    },
    labels: Object.fromEntries(columns.map((c) => [c.key, columnLabel(c)])),
    setCondition,
  };
}

/** Give each column that draws plain text a reader for it, so it can be searched and filtered. A
 *  column whose cell is an element names its words with `text`; one with no header (row actions)
 *  is left out. */
export function readableColumns<T>(columns: Column<T>[]): Column<T>[] {
  return columns.map((c) => {
    if (c.text || c.header === '' || c.header === null) return c;
    return {
      ...c,
      text: (r: T) => {
        const v = c.cell(r);
        return typeof v === 'string' || typeof v === 'number' ? String(v) : null;
      },
    };
  });
}

/** What the table says when the conditions hide every row ("Nothing matches." and a way out), or
 *  the screen's own empty state. */
export function filteredEmpty<T>(list: ListFilter<T>, empty: ReactNode, t: (k: string) => string): ReactNode {
  if (!list.filtering || list.total === 0) return empty;
  return createElement(EmptyState, {
    text: t('filter.nothing'),
    action: createElement(Button, { type: 'button', variant: 'ghost', onClick: list.clearAll }, t('filter.clearAll')),
  });
}
