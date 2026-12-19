// SPDX-License-Identifier: AGPL-3.0-only
// Review queue: where observations and the ledger disagree. Items arrive with the observation
// intake; until then the list is empty. Deciding an item comes with the first items.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { DataTable } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { listReviewItems, type ReviewItem } from '../services/api';

export function ReviewPage() {
  const { t, i18n } = useTranslation();
  const [rows, setRows] = useState<ReviewItem[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    listReviewItems('open')
      .then((r) => {
        if (live) setRows(r);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [attempt]);

  const when = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' });
  return (
    <Page layout="list">
      <PageHeader title={t('nav.review')} />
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
        <DataTable
          id="review"
          rows={rows ?? []}
          rowKey={(r) => r.id}
          columns={[
            { key: 'kind', header: t('cis.columns.kind'), width: 'minmax(140px, 1fr)', cell: (r) => t(`reviewKinds.${r.kind}`) },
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
            },
            { key: 'field', header: t('reviewQueue.field'), width: 'minmax(120px, 1fr)', cell: (r) => r.field ?? '—' },
            { key: 'since', header: t('reviewQueue.since'), width: 'minmax(150px, 1fr)', cell: (r) => when.format(new Date(r.created_at)) },
          ]}
          empty={
            rows === null ? null : (
              <EmptyState text={t('reviewQueue.empty')} action={<Link to="/sources">{t('nav.sources')}</Link>} />
            )
          }
        />
      )}
    </Page>
  );
}
