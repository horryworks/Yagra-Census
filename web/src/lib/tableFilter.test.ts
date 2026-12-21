// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { applyFilter, EMPTY_FILTER, isFiltering, type TextColumn } from './tableFilter';

interface Row {
  name: string;
  site: string | null;
  state: string;
}

const rows: Row[] = [
  { name: 'core-sw-01', site: 'site-a', state: 'Active' },
  { name: 'core-sw-02', site: 'site-a', state: 'Spare' },
  { name: 'ap-14', site: 'site-b', state: 'Active' },
  { name: 'fw-01', site: null, state: 'Active' },
];

const columns: TextColumn<Row>[] = [
  { key: 'name', text: (r) => r.name },
  { key: 'site', text: (r) => r.site },
  // A control column: no words, so no funnel and not searched.
  { key: 'state' },
];

describe('applyFilter', () => {
  it('keeps every row when nothing narrows', () => {
    expect(applyFilter(rows, columns, EMPTY_FILTER)).toHaveLength(4);
    expect(isFiltering(EMPTY_FILTER)).toBe(false);
  });

  it('searches every readable column, case-insensitively', () => {
    const f = { q: 'SITE-B', conditions: {} };
    expect(applyFilter(rows, columns, f).map((r) => r.name)).toEqual(['ap-14']);
    expect(isFiltering(f)).toBe(true);
  });

  it('never searches a column without text', () => {
    expect(applyFilter(rows, columns, { q: 'spare', conditions: {} })).toEqual([]);
  });

  it('keeps what a column contains, or with Exclude hides it', () => {
    const keep = { q: '', conditions: { site: { term: 'site-a', not: false } } };
    expect(applyFilter(rows, columns, keep).map((r) => r.name)).toEqual(['core-sw-01', 'core-sw-02']);
    const hide = { q: '', conditions: { site: { term: 'site-a', not: true } } };
    // An empty cell does not contain the term, so Exclude keeps it.
    expect(applyFilter(rows, columns, hide).map((r) => r.name)).toEqual(['ap-14', 'fw-01']);
  });

  it('ignores a blank term, whatever Exclude says', () => {
    const f = { q: ' ', conditions: { site: { term: '  ', not: true } } };
    expect(applyFilter(rows, columns, f)).toHaveLength(4);
    expect(isFiltering(f)).toBe(false);
  });

  it('needs the search and every condition at once', () => {
    const f = { q: 'core', conditions: { name: { term: '02', not: true } } };
    expect(applyFilter(rows, columns, f).map((r) => r.name)).toEqual(['core-sw-01']);
  });
});
