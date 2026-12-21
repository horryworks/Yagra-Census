// SPDX-License-Identifier: AGPL-3.0-only
// Review (ADR-023): the queue of where observations and the ledger disagree, and two parts of it on
// their own — Unclassified (a source found it, the ledger does not have it yet) and Retire
// candidates (not seen for a long time). Items arrive with the observation intake; deciding an item
// comes later (ADR-017).

import { useEffect, useMemo, useState } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { DataTable, type Column } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { FilterChips, FilterCount, FilterSearch } from '../components/ui/ListFilter';
import { filteredEmpty, useListFilter } from '../lib/listFilter';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { ResultCount, TableSpacer, TableToolbar } from '../components/ui/TableToolbar';
import { listReviewItems, type ReviewItem } from '../services/api';

/** Which items a part lists: all of the queue, or one kind of item. */
export type ReviewPart = 'queue' | 'unclassified' | 'retire_candidate';

const TITLES: Record<ReviewPart, string> = {
  queue: 'nav.items.queue',
  unclassified: 'nav.items.unclassified',
  retire_candidate: 'nav.items.retire',
};

export function ReviewPage({ part = 'queue' }: { part?: ReviewPart }) {
  const { t, i18n } = useTranslation();
  const [items, setItems] = useState<ReviewItem[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    listReviewItems('open')
      .then((r) => {
        if (live) setItems(r);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [attempt]);

  const rows = useMemo(
    () => (items ?? []).filter((r) => part === 'queue' || r.kind === part),
    [items, part],
  );
  const when = useMemo(
    () => new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' }),
    [i18n.language],
  );
  const columns = useMemo<Column<ReviewItem>[]>(
    () => [
      {
        key: 'kind',
        header: t('cis.columns.kind'),
        width: 'minmax(140px, 1fr)',
        cell: (r) => t(`reviewKinds.${r.kind}`),
        text: (r) => t(`reviewKinds.${r.kind}`),
      },
      {
        key: 'item',
        header: t('reviewQueue.item'),
        width: 'minmax(160px, 2fr)',
        cell: (r) =>
          r.ci_id ? (
            <Link className="dt-link" to={`/cis/${r.ci_id}`}>
              {r.ci_name}
            </Link>
          ) : (
            '—'
          ),
        text: (r) => r.ci_name,
      },
      { key: 'field', header: t('reviewQueue.field'), width: 'minmax(120px, 1fr)', cell: (r) => r.field ?? '—', text: (r) => r.field },
      {
        key: 'since',
        header: t('reviewQueue.since'),
        width: 'minmax(150px, 1fr)',
        cell: (r) => when.format(new Date(r.created_at)),
        text: (r) => when.format(new Date(r.created_at)),
        sortValue: (r) => r.created_at,
      },
    ],
    [t, when],
  );
  const list = useListFilter(columns, rows);

  return (
    <Page layout="list">
      <PageHeader title={t(TITLES[part])} />
      {failed ? (
        <EmptyState
          text={t('reviewQueue.failed')}
          action={
            <Button type="button" onClick={() => setAttempt((a) => a + 1)}>
              {t('actions.retry')}
            </Button>
          }
        />
      ) : (
        <>
          <TableToolbar>
            <FilterSearch list={list} />
            <FilterChips list={list} />
            <TableSpacer />
            {items && (
              <FilterCount list={list}>
                <ResultCount text={<Trans i18nKey="reviewQueue.count" count={rows.length} components={{ b: <strong /> }} />} />
              </FilterCount>
            )}
          </TableToolbar>
          <DataTable
            id={`review-${part}`}
            rows={list.rows}
            rowKey={(r) => r.id}
            columns={columns}
            filter={list.table}
            empty={
              items === null
                ? null
                : filteredEmpty(
                    list,
                    <EmptyState text={t(`reviewQueue.empty_${part}`)} action={<Link to="/sources">{t('nav.items.sources')}</Link>} />,
                    t,
                  )
            }
          />
        </>
      )}
    </Page>
  );
}
