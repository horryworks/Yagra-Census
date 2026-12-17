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
  const grid = { gridTemplateColumns: columns.map((c) => c.width).join(' ') };
  return (
    <div className="dt" id={id} role="table">
      <div className="dt-head" role="row" style={grid}>
        {columns.map((c) => (
          <div key={c.key} className="dt-h" role="columnheader">
            {c.header}
          </div>
        ))}
      </div>
      <div className="dt-scroll">
        {rows.length === 0 ? (
          <div className="dt-empty">{empty}</div>
        ) : (
          rows.map((r) => (
            <div key={rowKey(r)} className="dt-row" role="row" style={grid}>
              {columns.map((c) => (
                <div key={c.key} className="dt-cell" role="cell">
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
