// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { nextSort, sortRows, UNSORTED, type SortValues } from './tableSort';

interface Row {
  name: string;
  site: string | null;
  count: number | null;
}

const rows: Row[] = [
  { name: 'sw-10', site: 'site-b', count: 96 },
  { name: 'sw-2', site: null, count: 1100 },
  { name: 'ap-1', site: 'site-a', count: null },
  { name: 'fw-1', site: 'site-a', count: 4 },
];

const values: SortValues<Row> = { name: (r) => r.name, site: (r) => r.site, count: (r) => r.count };
const names = (rs: Row[]) => rs.map((r) => r.name);

describe('nextSort', () => {
  it('goes ascending, descending, then back to the list order', () => {
    const a = nextSort(UNSORTED, 'name');
    expect(a).toEqual({ by: 'name', dir: 'asc' });
    const d = nextSort(a, 'name');
    expect(d).toEqual({ by: 'name', dir: 'desc' });
    expect(nextSort(d, 'name')).toEqual(UNSORTED);
  });

  it('starts a new column ascending', () => {
    expect(nextSort({ by: 'name', dir: 'desc' }, 'site')).toEqual({ by: 'site', dir: 'asc' });
  });
});

describe('sortRows', () => {
  it('orders numbers inside text as numbers', () => {
    expect(names(sortRows(rows, { by: 'name', dir: 'asc' }, values))).toEqual(['ap-1', 'fw-1', 'sw-2', 'sw-10']);
  });

  it('orders numbers as numbers and puts the empty ones last both ways', () => {
    expect(names(sortRows(rows, { by: 'count', dir: 'asc' }, values))).toEqual(['fw-1', 'sw-10', 'sw-2', 'ap-1']);
    expect(names(sortRows(rows, { by: 'count', dir: 'desc' }, values))).toEqual(['sw-2', 'sw-10', 'fw-1', 'ap-1']);
  });

  it('keeps equal rows in the order they came, and blanks last when reversed', () => {
    expect(names(sortRows(rows, { by: 'site', dir: 'asc' }, values))).toEqual(['ap-1', 'fw-1', 'sw-10', 'sw-2']);
    expect(names(sortRows(rows, { by: 'site', dir: 'desc' }, values))).toEqual(['sw-10', 'ap-1', 'fw-1', 'sw-2']);
  });

  it('treats the drawn dash as empty', () => {
    const dashed = [{ v: '—' }, { v: 'b' }, { v: 'a' }];
    expect(sortRows(dashed, { by: 'v', dir: 'desc' }, { v: (r) => r.v }).map((r) => r.v)).toEqual(['b', 'a', '—']);
  });

  it('leaves the order alone when unsorted, and never sorts in place', () => {
    const copy = [...rows];
    expect(names(sortRows(rows, UNSORTED, values))).toEqual(names(copy));
    sortRows(rows, { by: 'name', dir: 'asc' }, values);
    expect(rows).toEqual(copy);
  });
});
