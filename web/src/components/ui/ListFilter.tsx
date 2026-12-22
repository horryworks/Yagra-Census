// SPDX-License-Identifier: AGPL-3.0-only
// Narrowing a list, as Yagra does it (ADR-023): a search box above the table that matches any
// column, a funnel beside each column header ("contains", with Exclude to hide what matches), the
// conditions in force as chips with "Clear all filters", and "N of M" while anything narrows.
//
// The list is held in the browser; the matching is `lib/tableFilter.ts`. A screen calls
// `useListFilter(columns, rows)` (`lib/listFilter.ts`), draws `FilterSearch` and `FilterChips` in its toolbar, passes
// `list.table` to `DataTable` and `list.rows` as its rows.

import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { Trans, useTranslation } from 'react-i18next';
import type { ListFilter } from '../../lib/listFilter';
import { isActive, type ColumnCondition } from '../../lib/tableFilter';
import { Button } from './Button';
import { ResultCount } from './TableToolbar';
import { SearchField } from './SearchField';
import { isComposing } from '../../lib/ime';
import './ListFilter.css';

/** The search box: the first thing in the toolbar. */
export function FilterSearch<T>({ list }: { list: ListFilter<T> }) {
  const { t } = useTranslation();
  return (
    <SearchField
      icon
      value={list.state.q}
      onChange={(e) => list.setQ(e.target.value)}
      onClear={() => list.setQ('')}
      placeholder={t('filter.search')}
      aria-label={t('filter.search')}
    />
  );
}

/** One chip per condition in force, then "Clear all filters". Nothing while nothing narrows. */
export function FilterChips<T>({ list }: { list: ListFilter<T> }) {
  const { t } = useTranslation();
  const active = Object.entries(list.state.conditions).filter(([, c]) => isActive(c));
  if (!list.filtering) return null;
  return (
    <>
      {active.map(([key, c]) => {
        const text = `${list.labels[key] ?? key}: ${c.not ? '≠ ' : ''}${c.term.trim()}`;
        return (
          <button
            key={key}
            type="button"
            className="fchip"
            aria-label={t('filter.removeChip', { filter: text })}
            onClick={() => list.setCondition(key, { term: '', not: false })}
          >
            {text}
            <span aria-hidden="true">✕</span>
          </button>
        );
      })}
      <Button type="button" variant="ghost" onClick={list.clearAll}>
        {t('filter.clearAll')}
      </Button>
    </>
  );
}

/** "N of M" while anything narrows; otherwise the screen's own count. */
export function FilterCount<T>({ list, children }: { list: ListFilter<T>; children: ReactNode }) {
  if (!list.filtering) return <>{children}</>;
  return (
    <ResultCount
      text={
        <Trans
          i18nKey="filter.count"
          values={{ shown: list.rows.length, total: list.total }}
          components={{ b: <strong /> }}
        />
      }
    />
  );
}

/** The funnel beside a header and what it opens: "contains", and Exclude. The panel is placed
 *  on `document.body` at the funnel's position, because the table scrolls sideways and would clip
 *  anything drawn inside it. */
export function HeaderFilter({
  label,
  value,
  onChange,
  align,
}: {
  label: string;
  value: ColumnCondition | undefined;
  onChange: (next: ColumnCondition) => void;
  align: 'start' | 'end';
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<{ top: number; left: number } | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const cond = value ?? { term: '', not: false };
  const active = isActive(cond);

  useLayoutEffect(() => {
    if (!open || !trigger.current) return;
    const r = trigger.current.getBoundingClientRect();
    const width = 260;
    const left = align === 'end' ? r.right - width : r.left;
    setPos({ top: r.bottom + 4, left: Math.max(8, Math.min(left, window.innerWidth - width - 8)) });
  }, [open, align]);

  // The box takes the caret once the panel is placed: before that it is not on the page.
  const placed = pos !== null;
  useEffect(() => {
    if (open && placed) input.current?.focus();
  }, [open, placed]);

  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      const n = e.target as Node;
      if (panel.current?.contains(n) || trigger.current?.contains(n)) return;
      setOpen(false);
    };
    const moved = () => setOpen(false);
    document.addEventListener('mousedown', away);
    window.addEventListener('resize', moved);
    window.addEventListener('scroll', moved, true);
    return () => {
      document.removeEventListener('mousedown', away);
      window.removeEventListener('resize', moved);
      window.removeEventListener('scroll', moved, true);
    };
  }, [open]);

  const close = () => {
    setOpen(false);
    setPos(null);
    trigger.current?.focus();
  };

  return (
    <>
      <button
        ref={trigger}
        type="button"
        className={`hf${active ? ' on' : ''}${open ? ' open' : ''}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={t('filter.open', { column: label })}
        onClick={() => setOpen((o) => !o)}
      >
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinejoin="round" aria-hidden="true">
          <path d="M3 5h18l-7 8.5V19l-4-2v-3.5z" />
        </svg>
        {active && <span className="hf-dot" aria-hidden="true" />}
      </button>
      {open &&
        pos &&
        createPortal(
          <div
            ref={panel}
            className="hf-panel"
            role="dialog"
            aria-label={t('filter.open', { column: label })}
            style={{ top: pos.top, left: pos.left }}
            onKeyDown={(e) => {
              if (e.key === 'Escape' && !isComposing(e.nativeEvent)) close();
            }}
          >
            <SearchField
              inputRef={input}
              value={cond.term}
              placeholder={t('filter.term')}
              aria-label={t('filter.term')}
              onChange={(e) => onChange({ ...cond, term: e.target.value })}
              onClear={() => onChange({ ...cond, term: '' })}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !isComposing(e.nativeEvent)) close();
              }}
            />
            <div className="hf-controls">
              <button
                type="button"
                className={cond.not ? 'hf-not on' : 'hf-not'}
                aria-pressed={cond.not}
                title={t('filter.excludeHint')}
                onClick={() => onChange({ ...cond, not: !cond.not })}
              >
                {t('filter.exclude')}
              </button>
            </div>
          </div>,
          document.body,
        )}
    </>
  );
}
