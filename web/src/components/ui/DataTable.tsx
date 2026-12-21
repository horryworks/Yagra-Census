// SPDX-License-Identifier: AGPL-3.0-only
// A list's table: a sticky header row, one grid row per item, and what an empty list says.
//
// The same v2 look as Yagra's `DataTable` (same class names, same CSS), without its windowing and
// resizing. A column with `text` gets Yagra's funnel beside its header when the screen passes
// `filter` (ADR-023, `ListFilter.tsx`), and its name becomes a sort button (`lib/tableSort.ts`); the
// rows arrive already sorted, since `useListFilter` sorts them. Census pages its lists from the
// server instead ("Load more"), so a page never holds more rows than it asked for; windowing comes
// back if that stops being true.

import type { ReactNode } from 'react';
import { columnLabel, type TableFilterBinding } from '../../lib/listFilter';
import { HeaderFilter } from './ListFilter';
import './DataTable.css';

export interface Column<T> {
  key: string;
  header: ReactNode;
  /** A CSS grid track: `minmax(160px, 2fr)`, `120px`. */
  width: string;
  cell: (row: T) => ReactNode;
  /** Let the cell's text run onto more lines instead of ending in "…" (a list of changes). */
  wrap?: boolean;
  /** The cell as plain text, for the search box and this column's funnel. A column without it
   *  (a control, a picture) is neither searched nor filtered. */
  text?: (row: T) => string | null | undefined;
  /** The column's name as text, when `header` is not a plain string. */
  label?: string;
  /** What the column orders by, when its `text` would order wrongly: a date drawn for people, a
   *  number drawn with separators. Without it the column sorts by `text`. */
  sortValue?: (row: T) => string | number | null | undefined;
}

export function DataTable<T>({
  id,
  columns,
  rows,
  rowKey,
  empty,
  filter,
}: {
  id: string;
  columns: Column<T>[];
  rows: T[];
  rowKey: (row: T) => string;
  /** Shown in place of the rows when there are none: an `EmptyState`. */
  empty: ReactNode;
  /** The list's column conditions (`useListFilter(...).table`): a funnel on each column with
   *  `text`. */
  filter?: TableFilterBinding;
}) {
  // The header and the rows share one minimum width (the sum of the columns' own minimums), so a
  // table too wide for its box scrolls sideways as one piece, with one scrollbar.
  const minWidth = columns.reduce((sum, c) => sum + minPx(c.width), 0);
  const grid = { gridTemplateColumns: columns.map((c) => c.width).join(' '), minWidth };
  return (
    <div className="dt" id={id} role="table">
      <div className="dt-head" role="row" style={grid}>
        {columns.map((c, i) => (
          <div key={c.key} className="dt-h" role="columnheader" aria-sort={ariaSort(filter, c)}>
            {filter && (c.sortValue || c.text) ? (
              <button
                type="button"
                className={filter.sort.by === c.key ? 'dt-h-sort on' : 'dt-h-sort'}
                onClick={() => filter.onSort(c.key)}
              >
                <span className="dt-h-label">{c.header}</span>
                <SortArrow dir={filter.sort.by === c.key ? filter.sort.dir : null} />
              </button>
            ) : (
              <span className="dt-h-label">{c.header}</span>
            )}
            {filter && c.text && (
              <HeaderFilter
                label={columnLabel(c)}
                value={filter.conditions[c.key]}
                onChange={(next) => filter.onChange(c.key, next)}
                align={i >= columns.length - 2 ? 'end' : 'start'}
              />
            )}
          </div>
        ))}
      </div>
      <div className="dt-scroll" style={{ minWidth }}>
        {rows.length === 0 ? (
          <div className="dt-empty">{empty}</div>
        ) : (
          rows.map((r) => (
            <div key={rowKey(r)} className="dt-row" role="row" style={grid}>
              {columns.map((c) => (
                <div key={c.key} className={c.wrap ? 'dt-cell wrap' : 'dt-cell'} role="cell">
                  {c.cell(r)}
                </div>
              ))}
            </div>
          ))
        )}
      </div>
    </div>
  );
}

function ariaSort<T>(filter: TableFilterBinding | undefined, c: Column<T>) {
  if (!filter || !(c.sortValue || c.text)) return undefined;
  if (filter.sort.by !== c.key) return 'none';
  return filter.sort.dir === 'asc' ? 'ascending' : 'descending';
}

/** ▲ or ▼ on the sorted column; both, faint, on one that can be sorted. */
function SortArrow({ dir }: { dir: 'asc' | 'desc' | null }) {
  const d = dir === 'asc' ? 'M5 2 9 8H1z' : dir === 'desc' ? 'M5 8 1 2h8z' : 'M5 0 8.5 4h-7zM5 10 1.5 6h7z';
  return (
    <svg className="dt-h-arrow" width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
      <path d={d} fill="currentColor" />
    </svg>
  );
}

/** The smallest width a grid track asks for, in px: `120px` → 120, `minmax(160px, 2fr)` → 160. */
function minPx(track: string): number {
  const m = /^(?:minmax\(\s*)?(\d+)px/.exec(track.trim());
  return m ? Number(m[1]) : 0;
}
