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
import { ADAPTERS, adapterForm, edgeRcUrl, MULTILINE_SECRETS, type Adapter } from '../lib/adapters';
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
    if (s.url) facts.push({ key: 'url', label: t('sources.url'), value: <span className="mono">{s.url}</span> });
    for (const o of adapterForm(s.adapter)?.options ?? []) {
      const v = s.options[o.key];
      facts.push({
        key: `o-${o.key}`,
        label: t(`sources.options.${o.key}`),
        value: v === undefined ? none : <span className="mono">{Array.isArray(v) ? t('sources.hostCount', { count: v.length }) : String(v)}</span>,
      });
    }
    facts.push(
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
  if (run.seen > 0 || run.contracts + run.sites + run.prefixes + run.addresses + run.people === 0) {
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
  if (run.people > 0) parts.push(t('sources.foundPeople', { count: run.people }));
  if (run.contracts > 0) parts.push(t('sources.foundContracts', { count: run.contracts }));
  if (run.skipped > 0) parts.push(t('sources.skipped', { count: run.skipped }));
  return <>{[at, ...parts].join(' · ')}</>;
}

type Draft = {
  adapter: Adapter;
  name: string;
  url: string;
  token: string;
  hours: string;
  caCert: string;
  options: Record<string, string>;
};
type DraftErrors = Partial<Record<string, string>>;

/** A stored option as the form edits it: a list of hosts is one per line. */
function optionText(v: unknown): string {
  if (Array.isArray(v)) return v.join('\n');
  return v === undefined || v === null ? '' : String(v);
}

function SourceModal({ source, onClose, onSaved }: { source?: Source; onClose: () => void; onSaved: () => void }) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState<Draft>({
    adapter: (source?.adapter as Adapter | null) ?? 'yagra',
    name: source?.name ?? '',
    url: source?.url ?? '',
    token: '',
    hours: source?.interval_hours ? String(source.interval_hours) : '',
    caCert: source?.ca_cert ?? '',
    options: Object.fromEntries(Object.entries(source?.options ?? {}).map(([k, v]) => [k, optionText(v)])),
  });
  const form = adapterForm(draft.adapter) ?? adapterForm('yagra')!;
  const setOption = (key: string) => (e: { target: { value: string } }) =>
    setDraft((d) => ({ ...d, options: { ...d.options, [key]: e.target.value } }));
  const pickAdapter = (adapter: Adapter) =>
    setDraft((d) => {
      const before = adapterForm(d.adapter);
      const next = adapterForm(adapter);
      // A URL left as the last tool's default follows the tool.
      const url = d.url.trim() === '' || d.url === before?.urlDefault ? (next?.urlDefault ?? '') : d.url;
      return { ...d, adapter, url, options: {} };
    });
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<DraftErrors>({});
  const [formError, setFormError] = useState<string | null>(null);
  const set = (k: keyof Draft) => (e: { target: { value: string } }) =>
    setDraft((d) => ({ ...d, [k]: e.target.value }));
  const multilineSecret = MULTILINE_SECRETS[form.secret];
  const setToken = (e: { target: { value: string } }) => {
    const token = e.target.value;
    const url = form.secret === 'edgeRc' ? edgeRcUrl(token) : undefined;
    setDraft((d) => ({ ...d, token, url: d.url.trim() === '' && url ? url : d.url }));
  };
  const hours = draft.hours.trim() === '' ? null : Number(draft.hours);
  const hoursOk = hours === null || (Number.isInteger(hours) && hours >= 1 && hours <= 168);
  // The stored token goes only to the server it was given for: a new URL, or trusting another
  // certificate, takes the token again.
  const targetChanged =
    source !== undefined &&
    ((form.url && draft.url.trim().replace(/\/+$/, '') !== source.url) ||
      draft.caCert.trim() !== (source.ca_cert ?? '').trim() ||
      form.options.some((o) => o.multiline && (draft.options[o.key] ?? '').trim() !== optionText(source.options[o.key]).trim()));
  const needsToken = source === undefined || targetChanged;
  const ready =
    draft.name.trim() !== '' &&
    (!form.url || draft.url.trim() !== '') &&
    (!needsToken || draft.token.trim() !== '') &&
    hoursOk;

  const submit = async () => {
    setBusy(true);
    setErrors({});
    setFormError(null);
    try {
      const options = Object.fromEntries(
        form.options
          .map((o): [string, string] => [o.key, (draft.options[o.key] ?? '').trim()])
          .filter(([, v]) => v !== ''),
      );
      const fields = {
        name: draft.name.trim(),
        ...(form.url ? { url: draft.url.trim() } : {}),
        token: multilineSecret || form.secret === 'password' ? draft.token : draft.token.trim(),
        interval_hours: hours,
        ca_cert: draft.caCert.trim() || null,
        options,
      };
      if (source) await updateSource(source.id, fields);
      else await createSource({ ...fields, adapter: draft.adapter });
      onSaved();
    } catch (e) {
      if (e instanceof ApiError && e.field?.startsWith('options.')) {
        const message =
          e.code === 'required'
            ? t('sources.bad.optionRequired')
            : e.field === 'options.hosts'
              ? t('sources.bad.optionHosts')
              : t('sources.bad.option');
        setErrors({ [e.field]: message });
      } else if (e instanceof ApiError && e.field && ['url', 'token', 'interval_hours', 'ca_cert'].includes(e.field)) {
        const message =
          e.field === 'token' && e.code === 'required'
            ? t('sources.tokenForUrl')
            : e.field === 'token'
              ? e.code === 'wrong_host'
                ? t('sources.bad.wrongHost')
                : t(`sources.bad.secret.${form.secret}`)
              : t(`sources.bad.${e.field}`);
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
            <Field label={t('sources.tool')}>
              <select className="field" value={draft.adapter} onChange={(e) => pickAdapter(e.target.value as Adapter)}>
                {ADAPTERS.map((a) => (
                  <option key={a} value={a}>
                    {t(`adapters.${a}`)}
                  </option>
                ))}
              </select>
            </Field>
          )}
          <Field label={t('cis.columns.name')} error={errors.name}>
            <input className="field" value={draft.name} maxLength={200} onChange={set('name')} />
          </Field>
          {form.url && (
            <Field label={t('sources.url')} error={errors.url}>
              <input
                className="field"
                type="url"
                placeholder={form.urlHint}
                value={draft.url}
                maxLength={500}
                onChange={set('url')}
              />
            </Field>
          )}
          {form.options.map((o) => (
            <Field key={o.key} label={t(`sources.options.${o.key}`)} error={errors[`options.${o.key}`]}>
              {o.multiline ? (
                <textarea
                  className="field mono"
                  rows={5}
                  spellCheck={false}
                  placeholder={o.hint}
                  value={draft.options[o.key] ?? ''}
                  onChange={setOption(o.key)}
                />
              ) : (
                <input
                  className="field mono"
                  placeholder={o.hint}
                  value={draft.options[o.key] ?? ''}
                  maxLength={200}
                  onChange={setOption(o.key)}
                />
              )}
            </Field>
          ))}
          <Field label={t(`sources.secret.${form.secret}`)} error={errors.token}>
            {multilineSecret ? (
              <textarea
                className="field mono"
                rows={4}
                spellCheck={false}
                autoComplete="off"
                placeholder={source?.has_token && !targetChanged ? t('sources.tokenKept') : multilineSecret}
                value={draft.token}
                onChange={setToken}
              />
            ) : (
              <input
                className="field"
                type="password"
                autoComplete="off"
                placeholder={source?.has_token && !targetChanged ? t('sources.tokenKept') : undefined}
                value={draft.token}
                maxLength={1000}
                onChange={set('token')}
              />
            )}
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
