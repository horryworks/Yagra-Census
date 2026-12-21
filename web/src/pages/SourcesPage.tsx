// SPDX-License-Identifier: AGPL-3.0-only
// Sources: who feeds Census observations (ADR-005, ADR-017). A pull source (Yagra, NetBox) is read
// by hand ("Run now") or every N hours; its card shows the schedule and how the last read went.
// While a read runs, the page looks again every two seconds.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '../components/ui/Button';
import { Card } from '../components/ui/Card';
import { Chip, ChipRow } from '../components/ui/Chip';
import { EmptyState } from '../components/ui/EmptyState';
import { Facts, type Fact } from '../components/ui/Facts';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { Segmented } from '../components/ui/Segmented';
import { saveError } from '../lib/ciForm';
import { ago } from '../lib/freshness';
import {
  ApiError,
  createSource,
  listSources,
  runSource,
  updateSource,
  type Source,
  type SourceRun,
} from '../services/api';
import { useCan } from '../components/shell/sessionContext';

const ADAPTERS = ['yagra', 'netbox', 'meraki'] as const;
/** What each tool's address looks like, as a hint in the empty field. */
const URL_HINT: Record<(typeof ADAPTERS)[number], string> = {
  yagra: 'https://yagra.example.com',
  netbox: 'https://netbox.example.com',
  meraki: 'https://api.meraki.com/api/v1',
};
type Adapter = (typeof ADAPTERS)[number];
const POLL_MS = 2000;

export function SourcesPage() {
  const { t } = useTranslation();
  const canEdit = useCan('manage_sources');
  const [rows, setRows] = useState<Source[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [editing, setEditing] = useState<Source | 'new' | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setFailed(false);
    listSources()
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

  const running = rows?.some((s) => s.last_run?.status === 'running') ?? false;
  useEffect(() => {
    if (!running) return;
    const timer = window.setTimeout(() => setAttempt((a) => a + 1), POLL_MS);
    return () => window.clearTimeout(timer);
  }, [running, attempt]);

  const reload = () => setAttempt((a) => a + 1);
  const runNow = async (s: Source) => {
    setError(null);
    try {
      await runSource(s.id);
    } catch (e) {
      setError(saveError(e, t).message);
    }
    reload();
  };

  return (
    <Page layout="sections">
      <PageHeader
        title={t('nav.sources')}
        actions={
          canEdit && (
            <Button type="button" variant="primary" onClick={() => setEditing('new')}>
              {t('sources.add')}
            </Button>
          )
        }
      />
      {failed && (
        <EmptyState
          text={t('sources.failed')}
          action={
            <Button type="button" onClick={reload}>
              {t('actions.retry')}
            </Button>
          }
        />
      )}
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      {rows?.map((s) => (
        <SourceCard key={s.id} source={s} onRun={() => void runNow(s)} onEdit={() => setEditing(s)} />
      ))}
      {editing && (
        <SourceModal
          source={editing === 'new' ? undefined : editing}
          onClose={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            reload();
          }}
        />
      )}
    </Page>
  );
}

function SourceCard({ source: s, onRun, onEdit }: { source: Source; onRun: () => void; onEdit: () => void }) {
  const { t, i18n } = useTranslation();
  const canEdit = useCan('manage_sources');
  const when = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' });
  const pull = s.delivery === 'pull';
  const running = s.last_run?.status === 'running';
  const none = <span className="muted">—</span>;

  const facts: Fact[] = [];
  if (pull) {
    facts.push(
      { key: 'url', label: t('sources.url'), value: <span className="mono">{s.url}</span> },
      {
        key: 'schedule',
        label: t('sources.schedule'),
        value: s.interval_hours ? t('sources.every', { count: s.interval_hours }) : t('sources.byHand'),
      },
      {
        key: 'lastRun',
        label: t('sources.lastRun'),
        value: s.last_run ? <RunLine run={s.last_run} adapter={s.adapter} /> : none,
      },
      {
        key: 'nextRun',
        label: t('sources.nextRun'),
        value: s.next_run_at && s.enabled ? when.format(new Date(s.next_run_at)) : none,
      },
      { key: 'cert', label: t('sources.caCert'), value: s.ca_cert ? t('sources.caCertSet') : none },
    );
  }
  facts.push(
    { key: 'objects', label: t('sources.objects'), value: s.objects },
    { key: 'linked', label: t('sources.linked'), value: s.linked },
    { key: 'seen', label: t('sources.lastSeen'), value: s.last_seen ? when.format(new Date(s.last_seen)) : none },
  );

  return (
    <Card
      title={s.name}
      actions={
        pull &&
        canEdit && (
          <>
            <Button type="button" variant="ghost" onClick={onEdit}>
              {t('actions.edit')}
            </Button>
            <Button type="button" disabled={running} onClick={onRun}>
              {running ? t('sources.running') : t('sources.runNow')}
            </Button>
          </>
        )
      }
    >
      <ChipRow>
        <Chip>{s.adapter ? t(`adapters.${s.adapter}`) : t(`deliveries.${s.delivery}`)}</Chip>
        {!s.enabled && <Chip>{t('sources.disabled')}</Chip>}
      </ChipRow>
      <Facts items={facts} />
    </Card>
  );
}

/** How a read went, in one line: when, and what it found or why it failed. */
function RunLine({ run, adapter }: { run: SourceRun; adapter: string | null }) {
  const { t, i18n } = useTranslation();
  if (run.status === 'running') return <>{t('sources.running')}</>;
  const at = ago(new Date(run.finished_at ?? run.started_at), new Date(), i18n.language);
  if (run.status === 'failed') {
    const reason =
      run.error === 'auth' && adapter === 'yagra'
        ? t('sources.errors.authYagra', { status: run.error_status })
        : t(`sources.errors.${run.error ?? 'unknown'}`, {
            status: run.error_status,
            defaultValue: t('sources.errors.unknown'),
          });
    return (
      <span className="field-error">
        {at} · {reason}
      </span>
    );
  }
  // Each kind of thing the run read says how many; a source that reads no devices (Meraki
  // licences) says nothing of devices.
  const parts: string[] = [];
  if (run.seen > 0 || run.contracts + run.sites + run.prefixes + run.addresses === 0) {
    parts.push(
      t('sources.found', {
        seen: run.seen,
        created: run.created_cis,
        linked: run.linked,
        review: run.candidates,
        gone: run.gone,
      }),
    );
  }
  if (run.sites + run.prefixes + run.addresses > 0) {
    parts.push(t('sources.foundRecords', { sites: run.sites, prefixes: run.prefixes, addresses: run.addresses }));
  }
  if (run.contracts > 0) parts.push(t('sources.foundContracts', { count: run.contracts }));
  if (run.skipped > 0) parts.push(t('sources.skipped', { count: run.skipped }));
  return <>{[at, ...parts].join(' · ')}</>;
}

type Draft = { adapter: Adapter; name: string; url: string; token: string; hours: string; caCert: string };
type DraftErrors = Partial<Record<'name' | 'url' | 'token' | 'interval_hours' | 'ca_cert', string>>;

function SourceModal({ source, onClose, onSaved }: { source?: Source; onClose: () => void; onSaved: () => void }) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState<Draft>({
    adapter: (source?.adapter as Adapter | null) ?? 'yagra',
    name: source?.name ?? '',
    url: source?.url ?? '',
    token: '',
    hours: source?.interval_hours ? String(source.interval_hours) : '',
    caCert: source?.ca_cert ?? '',
  });
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<DraftErrors>({});
  const [formError, setFormError] = useState<string | null>(null);
  const set = (k: keyof Draft) => (e: { target: { value: string } }) =>
    setDraft((d) => ({ ...d, [k]: e.target.value }));
  const hours = draft.hours.trim() === '' ? null : Number(draft.hours);
  const hoursOk = hours === null || (Number.isInteger(hours) && hours >= 1 && hours <= 168);
  // The stored token goes only to the server it was given for: a new URL, or trusting another
  // certificate, takes the token again.
  const targetChanged =
    source !== undefined &&
    (draft.url.trim().replace(/\/+$/, '') !== source.url || draft.caCert.trim() !== (source.ca_cert ?? '').trim());
  const needsToken = source === undefined || targetChanged;
  const ready =
    draft.name.trim() !== '' && draft.url.trim() !== '' && (!needsToken || draft.token.trim() !== '') && hoursOk;

  const submit = async () => {
    setBusy(true);
    setErrors({});
    setFormError(null);
    try {
      const fields = {
        name: draft.name.trim(),
        url: draft.url.trim(),
        token: draft.token.trim(),
        interval_hours: hours,
        ca_cert: draft.caCert.trim() || null,
      };
      if (source) await updateSource(source.id, fields);
      else await createSource({ ...fields, adapter: draft.adapter });
      onSaved();
    } catch (e) {
      if (e instanceof ApiError && e.field && ['url', 'token', 'interval_hours', 'ca_cert'].includes(e.field)) {
        const message =
          e.field === 'token' && e.code === 'required' ? t('sources.tokenForUrl') : t(`sources.bad.${e.field}`);
        setErrors({ [e.field]: message });
      } else {
        const err = saveError(e, t);
        if (err.field === 'name') setErrors({ name: err.message });
        else setFormError(err.message);
      }
      setBusy(false);
    }
  };

  return (
    <Modal
      title={source ? t('sources.edit') : t('sources.new')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={ready}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={source ? t('actions.save') : t('actions.register')}
        />
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (ready && !busy) void submit();
        }}
      >
        <Fields>
          {!source && (
            <Segmented
              label={t('sources.tool')}
              value={draft.adapter}
              options={ADAPTERS.map((a) => ({ value: a, label: t(`adapters.${a}`) }))}
              onChange={(adapter) => setDraft((d) => ({ ...d, adapter }))}
            />
          )}
          <Field label={t('cis.columns.name')} error={errors.name}>
            <input className="field" value={draft.name} maxLength={200} onChange={set('name')} />
          </Field>
          <Field label={t('sources.url')} error={errors.url}>
            <input
              className="field"
              type="url"
              placeholder={URL_HINT[draft.adapter]}
              value={draft.url}
              maxLength={500}
              onChange={set('url')}
            />
          </Field>
          <Field label={t('sources.token')} error={errors.token}>
            <input
              className="field"
              type="password"
              autoComplete="off"
              placeholder={source?.has_token && !targetChanged ? t('sources.tokenKept') : undefined}
              value={draft.token}
              maxLength={1000}
              onChange={set('token')}
            />
          </Field>
          <Field
            label={t('sources.runEvery')}
            unit={t('sources.hours')}
            error={hoursOk ? errors.interval_hours : t('sources.bad.interval_hours')}
          >
            <input
              className="field"
              type="number"
              inputMode="numeric"
              min={1}
              max={168}
              placeholder={t('sources.byHand')}
              value={draft.hours}
              onChange={set('hours')}
            />
          </Field>
          <Field label={t('sources.caCert')} error={errors.ca_cert}>
            <textarea
              className="field mono"
              rows={4}
              spellCheck={false}
              placeholder="-----BEGIN CERTIFICATE-----"
              value={draft.caCert}
              onChange={set('caCert')}
            />
          </Field>
          <FormError error={formError} />
        </Fields>
      </form>
    </Modal>
  );
}
