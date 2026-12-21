// SPDX-License-Identifier: AGPL-3.0-only
// One contract (ADR-021): what its source fills, on a card under the source's tag; what people
// record (the decision, the team, the notice period, a note), with Edit; and what it entitles.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link, useParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Card } from '../components/ui/Card';
import { FilteredTable } from '../components/ui/FilteredTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Facts } from '../components/ui/Facts';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { saveError } from '../lib/ciForm';
import { daysBetween, noticeBy, today } from '../lib/renewals';
import {
  ApiError,
  DECISIONS,
  getContract,
  listTeams,
  updateContract,
  type Contract,
  type ContractDetail,
  type Decision,
  type Team,
} from '../services/api';
import { RecordSourceTag } from './RecordSource';
import './Contracts.css';
import { useCan } from '../components/shell/sessionContext';

type Load =
  { state: 'loading' } | { state: 'missing' } | { state: 'failed' } | { state: 'ready'; contract: ContractDetail };

export function ContractDetailPage() {
  const { id = '' } = useParams();
  const { t, i18n } = useTranslation();
  const canEdit = useCan('edit_contracts');
  const [load, setLoad] = useState<Load>({ state: 'loading' });
  const [editing, setEditing] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    getContract(id)
      .then((c) => {
        if (live) setLoad({ state: 'ready', contract: c });
      })
      .catch((e: unknown) => {
        if (!live) return;
        const missing = e instanceof ApiError && (e.status === 404 || e.status === 400);
        setLoad({ state: missing ? 'missing' : 'failed' });
      });
    return () => {
      live = false;
    };
  }, [id, attempt]);

  const trail = [{ label: t('nav.contracts'), to: '/contracts' }];
  if (load.state !== 'ready') {
    return (
      <Page layout="sections">
        <PageHeader title={load.state === 'loading' ? '' : t('nav.contracts')} trail={trail} />
        {load.state === 'missing' && (
          <EmptyState text={t('contracts.missing')} action={<Link to="/contracts">{t('contracts.backToList')}</Link>} />
        )}
        {load.state === 'failed' && (
          <EmptyState
            text={t('contracts.failed')}
            action={
              <Button type="button" onClick={() => setAttempt((a) => a + 1)}>
                {t('actions.retry')}
              </Button>
            }
          />
        )}
      </Page>
    );
  }

  const c = load.contract;
  const nf = new Intl.NumberFormat(i18n.language);
  const count = (n: number | null) => (n === null ? '—' : nf.format(n));
  const left = c.ends_on ? daysBetween(today(), c.ends_on) : null;

  return (
    <Page layout="sections">
      <PageHeader
        title={c.name}
        trail={trail}
        actions={
          canEdit && (
            <Button type="button" onClick={() => setEditing(true)}>
              {t('actions.edit')}
            </Button>
          )
        }
      />
      <div className="contract-cards">
        <Card title={<RecordSourceTag source={c.source} />}>
          <Facts
            items={[
              { key: 'kind', label: t('contracts.kind'), value: t(`contracts.kinds.${c.kind}`) },
              { key: 'vendor', label: t('contracts.vendor'), value: c.party_name ?? '—' },
              {
                key: 'reference',
                label: t('contracts.reference'),
                value: <span className="mono">{c.reference ?? '—'}</span>,
              },
              { key: 'status', label: t('contracts.sourceStatus'), value: c.source_status ?? '—' },
              {
                key: 'term',
                label: t('contracts.term'),
                value: <span className="mono">{`${c.starts_on ?? '…'} – ${c.ends_on ?? '…'}`}</span>,
              },
              ...(left !== null ? [{ key: 'left', label: t('renewals.left'), value: <DaysLeft days={left} /> }] : []),
            ]}
          />
        </Card>
        <Card title={t('contracts.recorded')}>
          <Facts
            items={[
              { key: 'decision', label: t('contracts.decision'), value: t(`contracts.decisions.${c.decision}`) },
              { key: 'team', label: t('contracts.team'), value: c.owner_team_name ?? '—' },
              {
                key: 'notice',
                label: t('contracts.noticeBy'),
                value:
                  c.notice_days !== null && c.ends_on ? (
                    <span className="mono">{noticeBy(c.ends_on, c.notice_days)}</span>
                  ) : (
                    '—'
                  ),
              },
              { key: 'notes', label: t('contracts.notes'), value: <span className="notes">{c.notes ?? '—'}</span> },
            ]}
          />
        </Card>
        <Card title={t('contracts.entitlements')}>
          <FilteredTable
            id="entitlements"
            rows={c.entitlements}
            rowKey={(e) => e.id}
            columns={[
              { key: 'product', header: t('contracts.product'), width: 'minmax(160px, 2fr)', cell: (e) => e.product },
              {
                key: 'binds',
                header: t('contracts.bindsTo'),
                width: 'minmax(120px, 1fr)',
                cell: (e) => t(`contracts.binds.${e.binds_to}`),
              },
              {
                key: 'metric',
                header: t('contracts.metric'),
                width: 'minmax(100px, 1fr)',
                cell: (e) => t(`contracts.metrics.${e.metric}`),
              },
              {
                key: 'quantity',
                header: t('contracts.quantity'),
                width: 'minmax(80px, 1fr)',
                cell: (e) => count(e.quantity),
                sortValue: (e) => e.quantity,
              },
              { key: 'in_use', header: t('contracts.inUse'), width: 'minmax(80px, 1fr)', cell: (e) => count(e.in_use), sortValue: (e) => e.in_use },
              {
                key: 'ends',
                header: t('contracts.endsOn'),
                width: 'minmax(110px, 1fr)',
                cell: (e) => <span className="mono">{e.ends_on ?? c.ends_on ?? '—'}</span>,
                text: (e) => e.ends_on ?? c.ends_on,
              },
              { key: 'scope', header: t('contracts.scope'), width: 'minmax(120px, 1fr)', cell: (e) => e.scope ?? '—' },
            ]}
            empty={<EmptyState text={t('contracts.noEntitlements')} />}
          />
        </Card>
      </div>
      {editing && (
        <MeaningModal
          contract={c}
          onClose={() => setEditing(false)}
          onSaved={() => {
            setEditing(false);
            setAttempt((a) => a + 1);
          }}
        />
      )}
    </Page>
  );
}

/** "12 days left", "3 days ago": a word that says how pressing the date is. */
export function DaysLeft({ days }: { days: number }) {
  const { t } = useTranslation();
  const cls = days < 0 ? 'is-past' : days <= 30 ? 'is-soon' : days <= 90 ? 'is-near' : '';
  return (
    <span className={`renewal-left ${cls}`}>
      {days < 0 ? t('renewals.overdue', { count: -days }) : t('renewals.daysLeft', { count: days })}
    </span>
  );
}

/** What people record on a contract. What its source fills is not in the form at all. */
function MeaningModal({
  contract,
  onClose,
  onSaved,
}: {
  contract: Contract;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const [teams, setTeams] = useState<Team[]>([]);
  const [decision, setDecision] = useState<Decision>(contract.decision);
  const [team, setTeam] = useState(contract.owner_team_id ?? '');
  const [notice, setNotice] = useState(contract.notice_days === null ? '' : String(contract.notice_days));
  const [notes, setNotes] = useState(contract.notes ?? '');
  const [busy, setBusy] = useState(false);
  const [noticeError, setNoticeError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    listTeams()
      .then(setTeams)
      .catch(() => setError(t('errors.unreachable')));
  }, [t]);

  const submit = async () => {
    setNoticeError(null);
    setError(null);
    const days = notice.trim() === '' ? null : Number(notice);
    if (days !== null && (!Number.isInteger(days) || days < 0 || days > 730)) {
      setNoticeError(t('contracts.badNotice'));
      return;
    }
    setBusy(true);
    try {
      await updateContract(contract.id, {
        decision,
        owner_team_id: team || null,
        notice_days: days,
        notes: notes.trim() || null,
      });
      onSaved();
    } catch (e) {
      setError(saveError(e, t).message);
      setBusy(false);
    }
  };

  return (
    <Modal
      title={t('contracts.edit')}
      onClose={onClose}
      footer={
        <FormFooter busy={busy} onClose={onClose} onSubmit={() => void submit()} submitLabel={t('actions.save')} />
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (!busy) void submit();
        }}
      >
        <Fields>
          <Field label={t('contracts.decision')}>
            <select className="field" value={decision} onChange={(e) => setDecision(e.target.value as Decision)}>
              {DECISIONS.map((d) => (
                <option key={d} value={d}>
                  {t(`contracts.decisions.${d}`)}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t('contracts.team')}>
            <select className="field" value={team} onChange={(e) => setTeam(e.target.value)}>
              <option value="">—</option>
              {teams.map((tm) => (
                <option key={tm.id} value={tm.id}>
                  {tm.name}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t('contracts.noticeDays')} error={noticeError} unit={t('contracts.daysBefore')}>
            <input
              className="field mono"
              inputMode="numeric"
              value={notice}
              onChange={(e) => setNotice(e.target.value)}
            />
          </Field>
          <Field label={t('contracts.notes')}>
            <textarea
              className="field"
              rows={3}
              maxLength={2000}
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
            />
          </Field>
          <FormError error={error} />
        </Fields>
      </form>
    </Modal>
  );
}
