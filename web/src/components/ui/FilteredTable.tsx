// SPDX-License-Identifier: AGPL-3.0-only
// A `DataTable` with Yagra's narrowing on top (ADR-023): the toolbar row (search box, the chips of
// the conditions in force, the count) and the funnels on the headers. For the tables that are not a
// screen's main list — a card on a detail page, a Settings table — and for lists whose toolbar holds
// nothing else.
//
// A column whose cell is plain text is read as it is drawn. A column whose cell is an element (a
// link, a tag) names its words with `text`; one with neither, or with no header (row actions), is
// not narrowed by.

import { useMemo, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { DataTable, type Column } from './DataTable';
import { filteredEmpty, readableColumns, useListFilter } from '../../lib/listFilter';
import { FilterChips, FilterCount, FilterSearch } from './ListFilter';
import { TableSpacer, TableToolbar } from './TableToolbar';

export function FilteredTable<T>({
  id,
  columns,
  rows,
  rowKey,
  empty,
  tools,
  count,
}: {
  id: string;
  columns: Column<T>[];
  rows: T[];
  rowKey: (row: T) => string;
  empty: ReactNode;
  /** More of the toolbar, after the search box (a window, a picker). */
  tools?: ReactNode;
  /** The table's own count, shown while nothing narrows. */
  count?: ReactNode;
}) {
  const { t } = useTranslation();
  const readable = useMemo(() => readableColumns(columns), [columns]);
  const list = useListFilter(readable, rows);
  return (
    <>
      <TableToolbar>
        <FilterSearch list={list} />
        {tools}
        <FilterChips list={list} />
        <TableSpacer />
        <FilterCount list={list}>{count}</FilterCount>
      </TableToolbar>
      <DataTable
        id={id}
        columns={readable}
        rows={list.rows}
        rowKey={rowKey}
        filter={list.table}
        empty={filteredEmpty(list, empty, t)}
      />
    </>
  );
}
