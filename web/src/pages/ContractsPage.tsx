// SPDX-License-Identifier: AGPL-3.0-only
// Contracts & licences (ADR-021): every contract a source has filled, narrowed by kind and
// decision (kept in the URL). Each opens its own page with what it entitles.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { DataTable } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { ResultCount, TableSpacer, TableToolbar } from '../components/ui/TableToolbar';
import { CONTRACT_KINDS, DECISIONS, listContracts, type Contract } from '../services/api';
import { RecordSourceTag } from './RecordSource';
import './Contracts.css';

export function ContractsPage() {
  const { t } = useTranslation();
  const [params, setParams] = useSearchParams();
  const [rows, setRows] = useState<Contract[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const kind = params.get('kind') ?? '';
  const decision = params.get('decision') ?? '';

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

  const setFilter = (key: string, value: string) => {
    const next = new URLSearchParams(params);
    if (value) next.set(key, value);
    else next.delete(key);
    setParams(next, { replace: true });
  };
  const shown = (rows ?? []).filter((c) => (!kind || c.kind === kind) && (!decision || c.decision === decision));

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
        <TableToolbar>
          <label className="contracts-filter">
            {t('contracts.kind')}
            <select className="field" value={kind} onChange={(e) => setFilter('kind', e.target.value)}>
              <option value="">{t('cis.all')}</option>
              {CONTRACT_KINDS.map((k) => (
                <option key={k} value={k}>
                  {t(`contracts.kinds.${k}`)}
                </option>
              ))}
            </select>
          </label>
          <label className="contracts-filter">
            {t('contracts.decision')}
            <select className="field" value={decision} onChange={(e) => setFilter('decision', e.target.value)}>
              <option value="">{t('cis.all')}</option>
              {DECISIONS.map((d) => (
                <option key={d} value={d}>
                  {t(`contracts.decisions.${d}`)}
                </option>
              ))}
            </select>
          </label>
          <TableSpacer />
          <ResultCount text={t('contracts.count', { count: shown.length })} />
        </TableToolbar>
        <DataTable
          id="contracts"
          rows={shown}
          rowKey={(c) => c.id}
          columns={[
            {
              key: 'name',
              header: t('cis.columns.name'),
              width: 'minmax(220px, 3fr)',
              cell: (c) => <Link to={`/contracts/${c.id}`}>{c.name}</Link>,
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
            },
          ]}
          empty={<EmptyState text={t('contracts.noneMatch')} />}
        />
      </>
    );
  }

  return (
    <Page layout="list">
      <PageHeader title={t('nav.contracts')} />
      {body}
    </Page>
  );
}
