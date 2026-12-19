// SPDX-License-Identifier: AGPL-3.0-only
// A list's table: a sticky header row, one grid row per item, and what an empty list says.
//
// The same v2 look as Yagra's `DataTable` (same class names, same CSS), without its windowing,
// column filters and resizing. Census pages its lists from the server instead ("Load more"), so
// a page never holds more rows than it asked for; windowing comes back if that stops being true.

import type { ReactNode } from 'react';
import './DataTable.css';

export interface Column<T> {
  key: string;
  header: ReactNode;
  /** A CSS grid track: `minmax(160px, 2fr)`, `120px`. */
  width: string;
  cell: (row: T) => ReactNode;
  /** Let the cell's text run onto more lines instead of ending in "…" (a list of changes). */
  wrap?: boolean;
}

export function DataTable<T>({
  id,
  columns,
  rows,
  rowKey,
  empty,
}: {
  id: string;
  columns: Column<T>[];
  rows: T[];
  rowKey: (row: T) => string;
  /** Shown in place of the rows when there are none: an `EmptyState`. */
  empty: ReactNode;
}) {
  // The header and the rows share one minimum width (the sum of the columns' own minimums), so a
  // table too wide for its box scrolls sideways as one piece, with one scrollbar.
  const minWidth = columns.reduce((sum, c) => sum + minPx(c.width), 0);
  const grid = { gridTemplateColumns: columns.map((c) => c.width).join(' '), minWidth };
  return (
    <div className="dt" id={id} role="table">
      <div className="dt-head" role="row" style={grid}>
        {columns.map((c) => (
          <div key={c.key} className="dt-h" role="columnheader">
            {c.header}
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

/** The smallest width a grid track asks for, in px: `120px` → 120, `minmax(160px, 2fr)` → 160. */
function minPx(track: string): number {
  const m = /^(?:minmax\(\s*)?(\d+)px/.exec(track.trim());
  return m ? Number(m[1]) : 0;
}
