// SPDX-License-Identifier: AGPL-3.0-only
// Settings › System (ADR-022): Census health, Intake defaults, Fields & tags, Outbound
// connections, Export, Upgrade and About. A card that saves has its own Save; nothing saves by itself.
// Someone who may not change a page sees its values and no Save (Yagra ADR-056).

import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Chip } from '../../components/ui/Chip';
import { EmptyState } from '../../components/ui/EmptyState';
import { Facts } from '../../components/ui/Facts';
import { Field, Fields, FormError, FormFooter } from '../../components/ui/Form';
import { Modal } from '../../components/ui/Modal';
import { useCan } from '../../components/shell/sessionContext';
import { saveError } from '../../lib/ciForm';
import { ago } from '../../lib/freshness';
import { MoveModal, RunCard } from './UpgradeRun';
import { useRun } from './useRun';
import {
  addCustomField,
  checkReleases,
  deleteCustomField,
  downloadLedgerExport,
  getAbout,
  getBuild,
  getCiVocabulary,
  getHealth,
  getIntakeDefaults,
  getOutboundSettings,
  getUpgrade,
  listCustomFields,
  listOutbound,
  planUpgrade,
  saveIntakeDefaults,
  saveOutboundSettings,
  saveUpgradeSettings,
  updateCustomField,
  type Build,
  type CustomField,
  type Destination,
  type Direction,
  type FieldFormat,
  type Health,
  type IntakeDefaults,
  type OutboundSettings,
  type BuildProfile,
  type Mechanism,
  type UpgradePlan,
  type UpgradeState,
} from '../../services/api';

/** Loads once (and again on `reload`), with a retry line when the server does not answer. */
function useLoad<T>(load: () => Promise<T>): [T | null, () => void, ReactNode] {
  const { t } = useTranslation();
  const [value, setValue] = useState<T | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let live = true;
    setFailed(false);
    load()
      .then((v) => live && setValue(v))
      .catch(() => live && setFailed(true));
    return () => {
      live = false;
    };
    // `load` is a stable call to the API; reloading is what `attempt` is for.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attempt]);
  const reload = useCallback(() => setAttempt((a) => a + 1), []);
  const problem = failed ? (
    <EmptyState
      text={t('errors.unreachable')}
      action={
        <Button type="button" onClick={reload}>
          {t('actions.retry')}
        </Button>
      }
    />
  ) : null;
  return [value, reload, problem];
}

/** A card's Save row: what the last save did, and the button. */
function SaveRow({
  busy,
  saved,
  error,
  disabled,
  onSave,
  extra,
}: {
  busy: boolean;
  saved: boolean;
  error: string | null;
  disabled?: boolean;
  onSave: () => void;
  extra?: ReactNode;
}) {
  const { t } = useTranslation();
  return (
    <div className="settings-foot">
      {error && (
        <span className="field-error" role="alert">
          {error}
        </span>
      )}
      {saved && !error && <span className="settings-saved">{t('settings.saved')}</span>}
      {extra}
      <Button type="button" variant="primary" disabled={busy || disabled} onClick={onSave}>
        {t('actions.save')}
      </Button>
    </div>
  );
}

function bytes(n: number, lang: string): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  return `${new Intl.NumberFormat(lang, { maximumFractionDigits: i === 0 ? 0 : 1 }).format(v)} ${units[i]}`;
}

function When({ at }: { at: string | null }) {
  const { t, i18n } = useTranslation();
  if (!at) return <span className="muted">{t('settings.never')}</span>;
  // Always something past: a server clock a second ahead must not read as "in 1 second".
  const then = new Date(Math.min(new Date(at).getTime(), Date.now()));
  return <time dateTime={at}>{ago(then, new Date(), i18n.language)}</time>;
}

// --- Census health ---

export function HealthPart() {
  const { t, i18n } = useTranslation();
  const [h, , problem] = useLoad<Health>(getHealth);
  if (problem) return problem;
  if (!h) return null;
  const num = new Intl.NumberFormat(i18n.language);
  const tickOk = h.scheduler.last_tick !== null;
  return (
    <>
      <Card title={t('settings.health.status')}>
        <Facts
          items={[
            {
              key: 'db',
              label: t('settings.health.database'),
              value: (
                <>
                  <Chip>{t('settings.health.connected')}</Chip> PostgreSQL {h.database.version} ·{' '}
                  {bytes(h.database.bytes, i18n.language)}
                </>
              ),
            },
            {
              key: 'scheduler',
              label: t('settings.health.scheduler'),
              value: tickOk ? (
                <>
                  <Chip>{t('settings.health.running')}</Chip> <When at={h.scheduler.last_tick} />
                </>
              ) : (
                <Chip>{t('settings.health.starting')}</Chip>
              ),
            },
            {
              key: 'sources',
              label: t('nav.sources'),
              value: (
                <Link to="/sources">
                  {t('settings.health.sources', {
                    active: h.sources.active,
                    failing: h.sources.failing,
                  })}
                </Link>
              ),
            },
            {
              key: 'review',
              label: t('nav.review'),
              value: (
                <Link to="/review">{t('settings.health.open', { count: h.review_open })}</Link>
              ),
            },
            {
              key: 'up',
              label: t('settings.health.upSince'),
              value: new Intl.DateTimeFormat(i18n.language, {
                dateStyle: 'medium',
                timeStyle: 'short',
              }).format(new Date(h.started_at)),
            },
          ]}
        />
      </Card>
      <Card title={t('settings.health.jobs')}>
        <table className="settings-table">
          <thead>
            <tr>
              <th scope="col">{t('settings.health.job')}</th>
              <th scope="col">{t('settings.health.runs')}</th>
              <th scope="col">{t('settings.health.lastRun')}</th>
              <th scope="col">{t('settings.health.result')}</th>
            </tr>
          </thead>
          <tbody>
            {h.jobs.map((j) => (
              <tr key={j.key}>
                <td>{t(`settings.health.jobNames.${j.key}`)}</td>
                <td>{t(`settings.health.jobRuns.${j.key}`)}</td>
                <td>
                  <When at={j.last_run} />
                </td>
                <td>
                  {j.key === 'retire_sweep'
                    ? j.last_run && t('settings.health.candidates', { count: j.found ?? 0 })
                    : j.result && t(`settings.health.runResult.${j.result}`)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Card>
      <Card title={t('settings.health.storage')}>
        <table className="settings-table">
          <thead>
            <tr>
              <th scope="col">{t('settings.health.data')}</th>
              <th scope="col" className="num">
                {t('settings.health.rows')}
              </th>
              <th scope="col" className="num">
                {t('settings.health.size')}
              </th>
            </tr>
          </thead>
          <tbody>
            {h.storage.map((s) => (
              <tr key={s.key}>
                <td>{t(`settings.health.tables.${s.key}`)}</td>
                <td className="num">{num.format(s.rows)}</td>
                <td className="num">{bytes(s.bytes, i18n.language)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </Card>
    </>
  );
}

// --- Intake defaults ---

export function IntakePart() {
  const { t } = useTranslation();
  const canEdit = useCan('manage_settings');
  const [d, , problem] = useLoad<IntakeDefaults>(getIntakeDefaults);
  const [days, setDays] = useState<Record<string, string>>({});
  const [stale, setStale] = useState('');
  const [busy, setBusy] = useState<'retire' | 'stale' | null>(null);
  const [saved, setSaved] = useState<'retire' | 'stale' | null>(null);
  const [error, setError] = useState<{
    part: 'retire' | 'stale';
    text: string;
  } | null>(null);
  const [current, setCurrent] = useState<IntakeDefaults | null>(null);

  useEffect(() => {
    if (!d) return;
    setCurrent(d);
    setDays(Object.fromEntries(d.retire.map((r) => [r.kind, String(r.days ?? '')])));
    setStale(String(d.stale_days));
  }, [d]);

  if (problem) return problem;
  if (!current) return null;

  const valid = (s: string, max: number) => /^\d+$/.test(s) && Number(s) >= 1 && Number(s) <= max;
  const save = async (part: 'retire' | 'stale') => {
    setBusy(part);
    setError(null);
    setSaved(null);
    try {
      const next =
        part === 'retire'
          ? await saveIntakeDefaults({
              retire_days: Object.fromEntries(Object.entries(days).map(([k, v]) => [k, Number(v)])),
            })
          : await saveIntakeDefaults({ stale_days: Number(stale) });
      setCurrent(next);
      setSaved(part);
    } catch (e) {
      setError({ part, text: saveError(e, t).message });
    } finally {
      setBusy(null);
    }
  };
  const retireOk = Object.values(days).every((v) => valid(v, 3650));

  return (
    <>
      <Card title={t('settings.intake.retire')}>
        <table className="settings-table">
          <thead>
            <tr>
              <th scope="col">{t('cis.columns.kind')}</th>
              <th scope="col">{t('settings.intake.notSeenFor')}</th>
              <th scope="col" className="num">
                {t('settings.intake.candidatesNow')}
              </th>
            </tr>
          </thead>
          <tbody>
            {current.retire.map((r) => (
              <tr key={r.kind}>
                <td>{t(`kinds.${r.kind}`)}</td>
                <td>
                  <span className="ui-field-with-unit">
                    <input
                      className="field settings-days"
                      inputMode="numeric"
                      aria-label={t('settings.intake.daysFor', {
                        kind: t(`kinds.${r.kind}`),
                      })}
                      aria-invalid={valid(days[r.kind] ?? '', 3650) ? undefined : true}
                      disabled={!canEdit}
                      value={days[r.kind] ?? ''}
                      onChange={(e) => {
                        setSaved(null);
                        setDays((x) => ({ ...x, [r.kind]: e.target.value }));
                      }}
                    />
                    <span className="ui-field-unit">{t('settings.days')}</span>
                  </span>
                </td>
                <td className="num">
                  {r.candidates > 0 ? <Link to="/review">{r.candidates}</Link> : r.candidates}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {canEdit && (
          <SaveRow
            busy={busy === 'retire'}
            saved={saved === 'retire'}
            error={error?.part === 'retire' ? error.text : null}
            disabled={!retireOk}
            onSave={() => void save('retire')}
          />
        )}
      </Card>
      <Card title={t('settings.intake.freshness')}>
        <Fields>
          <Field label={t('settings.intake.staleAfter')} unit={t('settings.intake.daysNotSeen')}>
            <input
              className="field settings-days"
              inputMode="numeric"
              disabled={!canEdit}
              aria-invalid={valid(stale, 365) ? undefined : true}
              value={stale}
              onChange={(e) => {
                setSaved(null);
                setStale(e.target.value);
              }}
            />
          </Field>
        </Fields>
        {canEdit && (
          <SaveRow
            busy={busy === 'stale'}
            saved={saved === 'stale'}
            error={error?.part === 'stale' ? error.text : null}
            disabled={!valid(stale, 365)}
            onSave={() => void save('stale')}
          />
        )}
      </Card>
    </>
  );
}

// --- Fields & tags ---

const FORMATS: FieldFormat[] = ['text', 'number', 'date', 'list'];

export function FieldsPart() {
  const { t } = useTranslation();
  const canEdit = useCan('manage_settings');
  const [fields, reload, problem] = useLoad<CustomField[]>(listCustomFields);
  const [editing, setEditing] = useState<CustomField | 'new' | null>(null);
  const [error, setError] = useState<string | null>(null);
  if (problem) return problem;
  if (!fields) return null;
  const kindsText = (f: CustomField) =>
    f.kinds.length === 0
      ? t('settings.fields.allKinds')
      : f.kinds.map((k) => t(`kinds.${k}`)).join(', ');
  return (
    <Card
      title={t('settings.fields.custom')}
      actions={
        canEdit && (
          <Button type="button" onClick={() => setEditing('new')}>
            {t('settings.fields.add')}
          </Button>
        )
      }
    >
      {fields.length === 0 ? (
        <EmptyState text={t('settings.fields.none')} />
      ) : (
        <table className="settings-table">
          <thead>
            <tr>
              <th scope="col">{t('settings.fields.label')}</th>
              <th scope="col">{t('settings.fields.appliesTo')}</th>
              <th scope="col">{t('settings.fields.format')}</th>
              <th scope="col" className="num">
                {t('settings.fields.inUse')}
              </th>
              {canEdit && (
                <th scope="col">
                  <span className="sr-only">{t('settings.actions')}</span>
                </th>
              )}
            </tr>
          </thead>
          <tbody>
            {fields.map((f) => (
              <tr key={f.id}>
                <td>
                  {f.label} <span className="muted">{f.key}</span>
                </td>
                <td>{kindsText(f)}</td>
                <td>
                  {t(`settings.fields.formats.${f.format}`)}
                  {f.format === 'list' &&
                    ` · ${t('settings.fields.choiceCount', { count: f.choices.length })}`}
                </td>
                <td className="num">{f.in_use ?? 0}</td>
                {canEdit && (
                  <td className="num">
                    <Button type="button" variant="ghost" onClick={() => setEditing(f)}>
                      {t('actions.edit')}
                    </Button>
                    {(f.in_use ?? 0) === 0 && (
                      <Button
                        type="button"
                        variant="ghost"
                        onClick={() => {
                          setError(null);
                          deleteCustomField(f.id)
                            .then(reload)
                            .catch((e: unknown) => setError(saveError(e, t).message));
                        }}
                      >
                        {t('actions.delete')}
                      </Button>
                    )}
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <FormError error={error} />
      {editing && (
        <FieldModal
          field={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            reload();
          }}
        />
      )}
    </Card>
  );
}

function FieldModal({
  field,
  onClose,
  onSaved,
}: {
  field: CustomField | null;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const [kinds, setKinds] = useState<string[]>([]);
  const [label, setLabel] = useState(field?.label ?? '');
  const [key, setKey] = useState(field?.key ?? '');
  const [format, setFormat] = useState<FieldFormat>(field?.format ?? 'text');
  const [choices, setChoices] = useState((field?.choices ?? []).join('\n'));
  const [chosen, setChosen] = useState<string[]>(field?.kinds ?? []);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    getCiVocabulary()
      .then((v) => setKinds(v.kinds.map((k) => k.kind)))
      .catch(() => setKinds([]));
  }, []);
  // A key is made from the label until the person types one.
  const [keyTouched, setKeyTouched] = useState(field !== null);
  const autoKey = (l: string) =>
    l
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '_')
      .replace(/^[^a-z]+/, '')
      .replace(/_+$/, '')
      .slice(0, 40);
  const list = choices
    .split('\n')
    .map((c) => c.trim())
    .filter(Boolean);
  const keyOk = /^[a-z][a-z0-9_]{0,39}$/.test(key);
  const ready = label.trim() !== '' && keyOk && (format !== 'list' || list.length > 0);
  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      if (field) {
        await updateCustomField(field.id, {
          label: label.trim(),
          kinds: chosen,
          ...(field.format === 'list' ? { choices: list } : {}),
        });
      } else {
        await addCustomField({
          key,
          label: label.trim(),
          format,
          kinds: chosen,
          ...(format === 'list' ? { choices: list } : {}),
        });
      }
      onSaved();
    } catch (e) {
      setError(saveError(e, t).message);
      setBusy(false);
    }
  };
  return (
    <Modal
      title={field ? t('settings.fields.edit') : t('settings.fields.new')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={ready}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={field ? t('actions.save') : t('actions.register')}
        />
      }
    >
      <Fields>
        <Field label={t('settings.fields.label')}>
          <input
            className="field"
            value={label}
            maxLength={200}
            onChange={(e) => {
              setLabel(e.target.value);
              if (!keyTouched) setKey(autoKey(e.target.value));
            }}
          />
        </Field>
        <Field
          label={t('settings.fields.key')}
          error={key && !keyOk ? t('settings.fields.keyRule') : null}
        >
          <input
            className="field"
            value={key}
            disabled={field !== null}
            placeholder="asset_number"
            onChange={(e) => {
              setKeyTouched(true);
              setKey(e.target.value);
            }}
          />
        </Field>
        <Field label={t('settings.fields.format')}>
          <select
            className="field"
            value={format}
            disabled={field !== null}
            onChange={(e) => setFormat(e.target.value as FieldFormat)}
          >
            {FORMATS.map((f) => (
              <option key={f} value={f}>
                {t(`settings.fields.formats.${f}`)}
              </option>
            ))}
          </select>
        </Field>
        {format === 'list' && (
          <Field label={t('settings.fields.choices')}>
            <textarea
              className="field"
              rows={4}
              placeholder={t('settings.fields.choicesPlaceholder')}
              value={choices}
              onChange={(e) => setChoices(e.target.value)}
            />
          </Field>
        )}
        <fieldset className="ui-field">
          <legend className="ui-field-label">{t('settings.fields.appliesTo')}</legend>
          <label className="settings-check">
            <input type="checkbox" checked={chosen.length === 0} onChange={() => setChosen([])} />
            {t('settings.fields.allKinds')}
          </label>
          {kinds.map((k) => (
            <label key={k} className="settings-check">
              <input
                type="checkbox"
                checked={chosen.includes(k)}
                onChange={(e) =>
                  setChosen((c) => (e.target.checked ? [...c, k] : c.filter((x) => x !== k)))
                }
              />
              {t(`kinds.${k}`)}
            </label>
          ))}
        </fieldset>
        <FormError error={error} />
      </Fields>
    </Modal>
  );
}

// --- Outbound connections ---

export function OutboundPart() {
  const { t } = useTranslation();
  const canEdit = useCan('manage_settings');
  const [list, reloadList, problem] = useLoad(listOutbound);
  const [settings] = useLoad<OutboundSettings>(getOutboundSettings);
  const [draft, setDraft] = useState<OutboundSettings | null>(null);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (settings) setDraft(settings);
  }, [settings]);
  if (problem) return problem;
  if (!list || !draft) return null;

  const save = async (change: Partial<OutboundSettings>) => {
    setBusy(true);
    setError(null);
    setSaved(false);
    try {
      setDraft(await saveOutboundSettings(change));
      setSaved(true);
      reloadList();
    } catch (e) {
      setError(saveError(e, t).message);
    } finally {
      setBusy(false);
    }
  };
  const usedBy = (d: Destination) =>
    d.used_by.kind === 'source' ? (
      <Link to="/sources">{t('settings.outbound.source', { name: d.used_by.name })}</Link>
    ) : d.used_by.kind === 'upgrade' ? (
      <Link to="/settings/upgrade">{t('settings.outbound.upgrade')}</Link>
    ) : (
      <Link to="/settings/authentication">{t('settings.outbound.signIn')}</Link>
    );

  return (
    <>
      <Card
        title={t('settings.outbound.destinations')}
        actions={
          <label className="settings-check">
            <input
              type="checkbox"
              checked={!draft.sources_paused}
              disabled={!canEdit || busy}
              onChange={(e) => void save({ sources_paused: !e.target.checked })}
            />
            {t('settings.outbound.allowSources')}
          </label>
        }
      >
        {list.items.length === 0 ? (
          <EmptyState
            text={t('settings.outbound.none')}
            action={<Link to="/sources">{t('nav.sources')}</Link>}
          />
        ) : (
          <table className="settings-table">
            <thead>
              <tr>
                <th scope="col">{t('settings.outbound.destination')}</th>
                <th scope="col">{t('settings.outbound.usedBy')}</th>
                <th scope="col">{t('settings.outbound.route')}</th>
                <th scope="col">{t('settings.outbound.last')}</th>
              </tr>
            </thead>
            <tbody>
              {list.items.map((d) => (
                <tr key={`${d.destination}-${d.used_by.kind === 'source' ? d.used_by.id : d.used_by.kind}`}>
                  <td className="mono">{d.destination}</td>
                  <td>{usedBy(d)}</td>
                  <td>{t(`settings.outbound.routes.${d.route}`)}</td>
                  <td>
                    {!d.enabled ? (
                      <Chip>{t('settings.outbound.paused')}</Chip>
                    ) : d.last_ok === false ? (
                      <Chip>{t('settings.outbound.failed')}</Chip>
                    ) : (
                      <When at={d.last} />
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Card>
      <Card title={t('settings.outbound.proxy')}>
        <Fields>
          <Field label={t('settings.outbound.httpsProxy')}>
            <input
              className="field mono"
              disabled={!canEdit}
              placeholder={
                list.proxy_from === 'environment'
                  ? t('settings.outbound.fromEnvironment')
                  : 'http://proxy.example.com:3128'
              }
              value={draft.proxy}
              onChange={(e) => {
                setSaved(false);
                setDraft({ ...draft, proxy: e.target.value });
              }}
            />
          </Field>
          <Field label={t('settings.outbound.direct')}>
            <input
              className="field mono"
              disabled={!canEdit || draft.proxy.trim() === ''}
              placeholder="10.0.0.0/8, .example.internal"
              value={draft.no_proxy}
              onChange={(e) => {
                setSaved(false);
                setDraft({ ...draft, no_proxy: e.target.value });
              }}
            />
          </Field>
        </Fields>
        {canEdit && (
          <SaveRow
            busy={busy}
            saved={saved}
            error={error}
            onSave={() => void save({ proxy: draft.proxy, no_proxy: draft.no_proxy })}
          />
        )}
      </Card>
    </>
  );
}

// --- Export ---

export function ExportPart() {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  return (
    <Card title={t('settings.export.title')}>
      <table className="settings-table">
        <tbody>
          <tr>
            <td>{t('settings.export.ledger')}</td>
            <td className="muted">{t('settings.export.ledgerFormat')}</td>
            <td className="num">
              <Button
                type="button"
                disabled={busy}
                onClick={() => {
                  setBusy(true);
                  setError(null);
                  downloadLedgerExport()
                    .catch((e: unknown) => setError(saveError(e, t).message))
                    .finally(() => setBusy(false));
                }}
              >
                {t('settings.export.download')}
              </Button>
            </td>
          </tr>
        </tbody>
      </table>
      <FormError error={error} />
    </Card>
  );
}

// --- About ---

export function AboutPart() {
  const { t } = useTranslation();
  const [build, , problem] = useLoad<Build>(getBuild);
  const [about] = useLoad(getAbout);
  if (problem) return problem;
  if (!build) return null;
  return (
    <Card>
      <Facts
        items={[
          {
            key: 'product',
            label: t('settings.about.product'),
            value: `${about?.product ?? 'Yagra Census'} v${build.version}`,
          },
          {
            key: 'commit',
            label: t('settings.about.commit'),
            value: <span className="mono">{build.commit}</span>,
          },
          {
            key: 'schema',
            label: t('settings.about.schema'),
            value: build.schema ?? '—',
          },
          {
            key: 'licence',
            label: t('settings.about.licence'),
            value: 'AGPL-3.0-only',
          },
          {
            key: 'data',
            label: t('settings.about.data'),
            value: 'iso-codes 4.16.0 · tzdata',
          },
        ]}
      />
    </Card>
  );
}

const PROFILE_KEYS: Record<BuildProfile, string> = {
  release: 'settings.upgrade.profile.release',
  dev: 'settings.upgrade.profile.dev',
  unknown: 'settings.upgrade.profile.unknown',
};

/** What stands in the way of each state, and `null` when nothing does. */
const MECHANISM_KEYS: Record<Mechanism, string | null> = {
  unsupported: 'settings.upgrade.mechanism.unsupported',
  absent: 'settings.upgrade.mechanism.absent',
  stopped: 'settings.upgrade.mechanism.stopped',
  paused: 'settings.upgrade.mechanism.paused',
  ready: null,
};

const DIRECTION_KEYS: Record<Direction, string> = {
  upgrade: 'settings.upgrade.direction.upgrade',
  current: 'settings.upgrade.direction.current',
  same: 'settings.upgrade.direction.same',
  rollback: 'settings.upgrade.direction.rollback',
};

/** Why a check failed, in the registry's terms: its token and address are set on the host. */
const MOVE_KEYS: Record<Exclude<Direction, 'current'>, string> = {
  upgrade: 'settings.upgrade.pick',
  same: 'settings.upgrade.pick',
  rollback: 'settings.upgrade.back',
};

function checkErrorKey(code: string): string {
  switch (code) {
    case 'auth':
      return 'settings.upgrade.errors.auth';
    case 'http':
      return 'settings.upgrade.errors.http';
    case 'dns':
    case 'refused':
    case 'timeout':
    case 'unreachable':
      return 'settings.upgrade.errors.unreachable';
    case 'certificate':
    case 'tls':
    case 'tls_untrusted':
    case 'tls_name':
    case 'tls_expired':
      return 'settings.upgrade.errors.tls';
    default:
      return 'settings.upgrade.errors.unknown';
  }
}

/** Settings › Upgrade (ADR-025): what is running, which releases there are, and moving to one. */
export function UpgradePart() {
  const { t } = useTranslation();
  const [loaded, , problem] = useLoad<UpgradeState>(getUpgrade);
  const [latest, setLatest] = useState<UpgradeState | null>(null);
  const [moving, setMoving] = useState<UpgradePlan | null>(null);
  const u = latest ?? loaded;
  const reach = useRun(u, setLatest, setMoving);
  if (problem) return problem;
  if (!u) return null;
  const { schema } = u;
  return (
    <>
      <Card title={t('settings.upgrade.title')}>
        <Facts
          items={[
            {
              key: 'version',
              label: t('settings.upgrade.version'),
              value: (
                <>
                  v{u.version} <Chip>{t(PROFILE_KEYS[u.build_profile])}</Chip>
                </>
              ),
            },
            {
              key: 'commit',
              label: t('settings.upgrade.commit'),
              value: <span className="mono">{u.commit}</span>,
            },
            {
              key: 'schema',
              label: t('settings.upgrade.schema'),
              value:
                schema.ahead.length > 0
                  ? t('settings.upgrade.schemaAhead', {
                      applied: schema.embedded ?? '—',
                      count: schema.ahead.length,
                    })
                  : (schema.applied ?? '—'),
            },
            {
              key: 'floor',
              label: t('settings.upgrade.floor'),
              value: schema.rollback_floor
                ? t('settings.upgrade.floorFrom', { version: schema.rollback_floor })
                : t('settings.upgrade.floorAny'),
            },
          ]}
        />
      </Card>
      {u.mechanism === 'unsupported' ? (
        <Card>
          <EmptyState text={t('settings.upgrade.mechanism.unsupported')} />
        </Card>
      ) : (
        <>
          {u.run && <RunCard run={u.run} reach={reach} />}
          <ReleasesCard u={u} onChange={setLatest} onMove={setMoving} />
        </>
      )}
      {moving && (
        <MoveModal
          u={u}
          plan={moving}
          onClose={() => setMoving(null)}
          onStarted={(next) => {
            setMoving(null);
            setLatest(next);
          }}
        />
      )}
    </>
  );
}

function ReleasesCard({
  u,
  onChange,
  onMove,
}: {
  u: UpgradeState;
  onChange: (u: UpgradeState) => void;
  /** A release that has been fetched and looked at was picked. */
  onMove: (p: UpgradePlan) => void;
}) {
  const { t } = useTranslation();
  const canSettings = useCan('manage_settings');
  const canAccess = useCan('manage_access');
  const canEdit = canSettings && canAccess;
  const [busy, setBusy] = useState<'check' | 'save' | 'plan' | null>(null);
  const [error, setError] = useState<string | null>(null);
  const run = async (what: 'check' | 'save' | 'plan', request: () => Promise<UpgradeState>) => {
    setBusy(what);
    setError(null);
    try {
      onChange(await request());
    } catch (e) {
      setError(saveError(e, t).message);
    } finally {
      setBusy(null);
    }
  };
  const blocked = MECHANISM_KEYS[u.mechanism];
  const canMove = busy === null && u.mechanism === 'ready' && u.run?.state !== 'running';
  const pick = (tag: string) => {
    if (u.plan?.tag === tag) onMove(u.plan);
    else void run('plan', () => planUpgrade(tag));
  };
  return (
    <Card
      title={t('settings.upgrade.releases')}
      actions={
        <>
          <label className="settings-check">
            <input
              type="checkbox"
              checked={u.settings.enabled}
              disabled={!canEdit || busy !== null}
              onChange={(e) => {
                const enabled = e.target.checked;
                void run('save', () => saveUpgradeSettings({ enabled }));
              }}
            />
            {t('settings.upgrade.allow')}
          </label>
          <label className="settings-check">
            <input
              type="checkbox"
              checked={u.settings.daily_check}
              disabled={!canEdit || busy !== null || !u.settings.enabled}
              onChange={(e) => {
                const daily_check = e.target.checked;
                void run('save', () => saveUpgradeSettings({ daily_check }));
              }}
            />
            {t('settings.upgrade.daily')}
          </label>
          {canEdit && (
            <Button
              type="button"
              disabled={busy !== null || u.mechanism !== 'ready'}
              onClick={() => void run('check', checkReleases)}
            >
              {t(busy === 'check' ? 'settings.upgrade.checking' : 'settings.upgrade.checkNow')}
            </Button>
          )}
        </>
      }
    >
      <FormError error={error} />
      {blocked && (
        <p className={u.mechanism === 'absent' ? 'field-error' : 'muted'}>
          {u.mechanism === 'paused' ? (
            <Link to="/settings/outbound">{t(blocked)}</Link>
          ) : (
            t(blocked)
          )}
        </p>
      )}
      {u.check.at && (
        <p className="muted">
          {t('settings.upgrade.checked')} <When at={u.check.at} />
          {u.check.error && (
            <>
              {' · '}
              <span className="field-error">
                {t(checkErrorKey(u.check.error), { status: u.check.error_status })}
              </span>
            </>
          )}
        </p>
      )}
      {u.releases.length === 0 ? (
        (!u.check.at || !u.check.error) && (
          <EmptyState
            text={t(u.check.at ? 'settings.upgrade.noReleases' : 'settings.upgrade.notChecked')}
          />
        )
      ) : (
        <table className="settings-table">
          <thead>
            <tr>
              <th scope="col">{t('settings.upgrade.version')}</th>
              <th scope="col">{t('settings.upgrade.compared')}</th>
              {canEdit && (
                <th scope="col">
                  <span className="sr-only">{t('settings.actions')}</span>
                </th>
              )}
            </tr>
          </thead>
          <tbody>
            {u.releases.map((r) => (
              <tr key={r.tag}>
                <td className="mono">{r.tag}</td>
                <td>
                  {r.below_floor ? (
                    <span className="muted">{t('settings.upgrade.belowFloor')}</span>
                  ) : r.direction === 'current' ? (
                    <Chip>{t(DIRECTION_KEYS.current)}</Chip>
                  ) : (
                    t(DIRECTION_KEYS[r.direction])
                  )}
                </td>
                {canEdit && (
                  <td className="num">
                    {r.direction !== 'current' && (
                      <Button
                        type="button"
                        aria-label={`${t(MOVE_KEYS[r.direction])} ${r.tag}`}
                        disabled={!canMove || r.below_floor}
                        onClick={() => pick(r.tag)}
                      >
                        {t(MOVE_KEYS[r.direction])}
                      </Button>
                    )}
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Card>
  );
}
