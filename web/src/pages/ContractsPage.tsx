// SPDX-License-Identifier: AGPL-3.0-only
// Contracts (ADR-021, ADR-023): every contract a source has filled, narrowed with the search box
// and the column funnels. Each opens its own page with what it entitles.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { EmptyState } from '../components/ui/EmptyState';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { FilteredTable } from '../components/ui/FilteredTable';
import { ResultCount } from '../components/ui/TableToolbar';
import { listContracts, type Contract } from '../services/api';
import { RecordSourceTag } from './RecordSource';
import './Contracts.css';

export function ContractsPage() {
  const { t } = useTranslation();
  const [rows, setRows] = useState<Contract[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    listContracts()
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

  let body;
  if (failed) {
    body = (
      <EmptyState
        text={t('contracts.failed')}
        action={
          <Button type="button" onClick={() => setAttempt((a) => a + 1)}>
            {t('actions.retry')}
          </Button>
        }
      />
    );
  } else if (rows && rows.length === 0) {
    body = <EmptyState text={t('contracts.empty')} action={<Link to="/sources">{t('nav.sources')}</Link>} />;
  } else if (rows) {
    body = (
      <>
        <FilteredTable
          id="contracts"
          rows={rows}
          count={<ResultCount text={t('contracts.count', { count: rows.length })} />}
          rowKey={(c) => c.id}
          columns={[
            {
              key: 'name',
              header: t('cis.columns.name'),
              width: 'minmax(220px, 3fr)',
              cell: (c) => <Link to={`/contracts/${c.id}`}>{c.name}</Link>,
              text: (c) => c.name,
            },
            {
              key: 'kind',
              header: t('contracts.kind'),
              width: 'minmax(110px, 1fr)',
              cell: (c) => t(`contracts.kinds.${c.kind}`),
            },
            {
              key: 'vendor',
              header: t('contracts.vendor'),
              width: 'minmax(120px, 1fr)',
              cell: (c) => c.party_name ?? '—',
            },
            {
              key: 'ends',
              header: t('contracts.endsOn'),
              width: 'minmax(110px, 1fr)',
              cell: (c) => <span className="mono">{c.ends_on ?? '—'}</span>,
              text: (c) => c.ends_on,
            },
            {
              key: 'decision',
              header: t('contracts.decision'),
              width: 'minmax(110px, 1fr)',
              cell: (c) => t(`contracts.decisions.${c.decision}`),
            },
            {
              key: 'source',
              header: t('ipam.source'),
              width: 'minmax(120px, 1fr)',
              cell: (c) => <RecordSourceTag source={c.source} when={false} />,
              text: (c) => c.source?.name ?? t('ipam.enteredHere'),
            },
          ]}
          empty={<EmptyState text={t('contracts.noneMatch')} />}
        />
      </>
    );
  }

  return (
    <Page layout="list">
      <PageHeader title={t('nav.items.contracts')} />
      {body}
    </Page>
  );
}
