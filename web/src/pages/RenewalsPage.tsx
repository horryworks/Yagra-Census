// SPDX-License-Identifier: AGPL-3.0-only
// Renewals (ADR-021; in Operations since ADR-023): contracts ending within 3, 6 or 12 months, and those past their end that
// are not cancelled, soonest first. The decision is set right here; the rest is on the contract.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { EmptyState } from '../components/ui/EmptyState';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { Segmented } from '../components/ui/Segmented';
import { FilteredTable } from '../components/ui/FilteredTable';
import { ResultCount } from '../components/ui/TableToolbar';
import { saveError } from '../lib/ciForm';
import { daysBetween, noticeBy, today } from '../lib/renewals';
import { DECISIONS, listRenewals, updateContract, type Contract, type Decision } from '../services/api';
import { DaysLeft } from './ContractDetailPage';
import './Contracts.css';
import { useCan } from '../components/shell/sessionContext';

const WINDOWS = ['3', '6', '12'] as const;
type Window = (typeof WINDOWS)[number];

export function RenewalsPage() {
  const { t } = useTranslation();
  const canEdit = useCan('edit_contracts');
  const [params, setParams] = useSearchParams();
  const raw = params.get('months');
  const months: Window = raw === '6' || raw === '12' ? raw : '3';
  const [rows, setRows] = useState<Contract[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    listRenewals(Number(months) as 3 | 6 | 12)
      .then((r) => {
        if (live) setRows(r);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [months, attempt]);

  const decide = (c: Contract, decision: Decision) => {
    setError(null);
    updateContract(c.id, { decision })
      .then((saved) => setRows((rs) => rs?.map((r) => (r.id === c.id ? saved : r)) ?? null))
      .catch((e: unknown) => setError(saveError(e, t).message));
  };
  const now = today();

  let body;
  if (failed) {
    body = (
      <EmptyState
        text={t('renewals.failed')}
        action={
          <Button type="button" onClick={() => setAttempt((a) => a + 1)}>
            {t('actions.retry')}
          </Button>
        }
      />
    );
  } else if (rows) {
    body = (
      <>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <FilteredTable
          id="renewals"
          rows={rows}
          tools={
            <Segmented
              label={t('renewals.window')}
              value={months}
              options={WINDOWS.map((w) => ({ value: w, label: t('renewals.months', { count: Number(w) }) }))}
              onChange={(w) => setParams({ months: w }, { replace: true })}
            />
          }
          count={<ResultCount text={t('contracts.count', { count: rows.length })} />}
          rowKey={(c) => c.id}
          columns={[
            {
              key: 'ends',
              header: t('contracts.endsOn'),
              width: 'minmax(110px, 1fr)',
              cell: (c) => <span className="mono">{c.ends_on}</span>,
              text: (c) => c.ends_on,
            },
            {
              key: 'left',
              header: t('renewals.left'),
              width: 'minmax(110px, 1fr)',
              cell: (c) => (c.ends_on ? <DaysLeft days={daysBetween(now, c.ends_on)} /> : '—'),
              text: (c) => (c.ends_on ? String(daysBetween(now, c.ends_on)) : null),
              sortValue: (c) => (c.ends_on ? daysBetween(now, c.ends_on) : null),
            },
            {
              key: 'name',
              header: t('cis.columns.name'),
              width: 'minmax(220px, 3fr)',
              cell: (c) => <Link to={`/contracts/${c.id}`}>{c.name}</Link>,
              text: (c) => c.name,
            },
            {
              key: 'decision',
              header: t('contracts.decision'),
              width: 'minmax(140px, 1fr)',
              cell: (c) =>
                !canEdit ? (
                  t(`contracts.decisions.${c.decision}`)
                ) : (
                  <select
                    className="field"
                    aria-label={t('renewals.decisionFor', { name: c.name })}
                    value={c.decision}
                    onChange={(e) => decide(c, e.target.value as Decision)}
                  >
                    {DECISIONS.map((d) => (
                      <option key={d} value={d}>
                        {t(`contracts.decisions.${d}`)}
                      </option>
                    ))}
                  </select>
                ),
              text: (c) => t(`contracts.decisions.${c.decision}`),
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
              key: 'notice',
              header: t('contracts.noticeBy'),
              width: 'minmax(110px, 1fr)',
              cell: (c) =>
                c.notice_days !== null && c.ends_on ? (
                  <span className="mono">{noticeBy(c.ends_on, c.notice_days)}</span>
                ) : (
                  '—'
                ),
              text: (c) => (c.notice_days !== null && c.ends_on ? noticeBy(c.ends_on, c.notice_days) : null),
            },
          ]}
          empty={<EmptyState text={t('renewals.empty', { count: Number(months) })} />}
        />
      </>
    );
  }

  return (
    <Page layout="list">
      <PageHeader title={t('nav.items.renewals')} />
      {body}
    </Page>
  );
}
