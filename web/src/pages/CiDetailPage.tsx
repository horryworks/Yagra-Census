// SPDX-License-Identifier: AGPL-3.0-only
// One configuration item, split by a sub-menu (the mock): Overview, Ledger & observed, Services,
// Sources and History. Observed values come from the sources linked to the item (ADR-017), each
// with its source's name and how long ago it was seen (ADR-010).

import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link, useParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Card } from '../components/ui/Card';
import { Chip, ChipRow } from '../components/ui/Chip';
import { FilteredTable } from '../components/ui/FilteredTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Facts, type Fact } from '../components/ui/Facts';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { SubNav, WithSubNav } from '../components/ui/SubNav';
import { editableFields, saveError } from '../lib/ciForm';
import { ago } from '../lib/freshness';
import { fieldChanges, type FieldChange } from '../lib/history';
import { pickName, useNameMode } from '../lib/nameMode';
import { takesMembers } from '../lib/serviceTiers';
import {
  addMember,
  ApiError,
  getCi,
  getCiHistory,
  getCiServices,
  getCiVocabulary,
  listCustomFields,
  listObservations,
  listPlaces,
  listServices,
  listTeams,
  removeMember,
  type Ci,
  type CiService,
  type CiVocabulary,
  type HistoryEntry,
  type Observation,
  type Place,
  type Service,
  type CustomField,
  type Team,
} from '../services/api';
import { fieldsOf } from '../lib/customFields';
import { KIND_LIST } from '../nav';
import { EditCiModal } from './EditCiModal';
import './CiDetailPage.css';
import { useCan } from '../components/shell/sessionContext';

type Part = 'overview' | 'ledger' | 'services' | 'sources' | 'history';

interface Data {
  ci: Ci;
  vocab: CiVocabulary;
  memberOf: CiService[];
  services: Service[];
  places: Place[];
  teams: Team[];
  observations: Observation[];
  /** The custom fields this CI shows (Settings › Fields & tags). */
  custom: CustomField[];
}

type Load = { state: 'loading' } | { state: 'missing' } | { state: 'failed' } | ({ state: 'ready' } & Data);

export function CiDetailPage() {
  const { id = '' } = useParams();
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [load, setLoad] = useState<Load>({ state: 'loading' });
  const [part, setPart] = useState<Part>('overview');
  const [editing, setEditing] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setLoad({ state: 'loading' });
    Promise.all([
      getCi(id),
      getCiVocabulary(),
      getCiServices(id),
      listServices(),
      listPlaces(),
      listTeams(),
      listObservations(id),
      listCustomFields(),
    ])
      .then(([ci, vocab, memberOf, services, places, teams, observations, fields]) => {
        const custom = fieldsOf(fields, ci.kind, ci.custom);
        if (live) setLoad({ state: 'ready', ci, vocab, memberOf, services, places, teams, observations, custom });
      })
      .catch((e: unknown) => {
        if (!live) return;
        // A malformed id is refused by the path extractor before the handler runs (400).
        const missing = e instanceof ApiError && (e.status === 404 || e.status === 400);
        setLoad({ state: missing ? 'missing' : 'failed' });
      });
    return () => {
      live = false;
    };
  }, [id, attempt]);

  // Back to the list of the item's kind (ADR-023); "All items" until the kind is known.
  const kind = load.state === 'ready' ? load.ci.kind : null;
  const trail = kind && KIND_LIST[kind]
    ? [{ label: t(`kindLists.${kind}`), to: KIND_LIST[kind] }]
    : [{ label: t('cis.allItems'), to: '/cis' }];

  if (load.state !== 'ready') {
    return (
      <Page layout="sections">
        <PageHeader title={load.state === 'loading' ? '' : t('cis.allItems')} trail={trail} />
        {load.state === 'missing' && (
          <EmptyState text={t('ci.missing')} action={<Link to="/cis">{t('ci.backToList')}</Link>} />
        )}
        {load.state === 'failed' && (
          <EmptyState
            text={t('ci.failed')}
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

  const { ci, vocab, memberOf } = load;
  const fields = editableFields(vocab, ci.kind);
  // Editing is drawn only for someone who may, and only when there is something to write.
  const editable = canEdit && (fields.length > 0 || load.custom.length > 0);
  // A CI's criticality is the highest of its services' (1 = critical), worked out on read.
  const criticality = memberOf.length ? Math.min(...memberOf.map((s) => s.criticality)) : null;
  const reload = () => setAttempt((a) => a + 1);

  const parts = [
    { key: 'overview', label: t('ci.parts.overview') },
    { key: 'ledger', label: t('ci.parts.ledger') },
    {
      key: 'services',
      label: t('nav.services'),
      count: memberOf.filter((s) => s.relation === 'member').length,
    },
    { key: 'sources', label: t('nav.sources'), count: load.observations.length },
    { key: 'history', label: t('ci.parts.history') },
  ];

  return (
    <Page layout="sections">
      <PageHeader
        title={ci.name}
        trail={trail}
        actions={
          editable && (
            <Button type="button" onClick={() => setEditing(true)}>
              {t('actions.edit')}
            </Button>
          )
        }
      />
      <ChipRow>
        <Chip>{t(`kinds.${ci.kind}`)}</Chip>
        <Chip>{t(`lifecycles.${ci.lifecycle}`)}</Chip>
        <Chip>{t(`review.${ci.review}`)}</Chip>
        {criticality !== null && (
          <Chip>{t('ci.criticality', { level: t(`criticality.${criticality}`) })}</Chip>
        )}
      </ChipRow>
      <WithSubNav
        nav={
          <SubNav
            label={t('ci.parts.label')}
            items={parts}
            current={part}
            onSelect={(k) => setPart(k as Part)}
          />
        }
      >
        {part === 'overview' && <OverviewPart data={load} onEdit={editable ? () => setEditing(true) : undefined} goTo={setPart} />}
        {part === 'ledger' && <LedgerPart data={load} />}
        {part === 'services' && <ServicesPart data={load} onChanged={reload} />}
        {part === 'sources' && <SourcesPart observations={load.observations} />}
        {part === 'history' && <HistoryPart ci={ci} places={load.places} teams={load.teams} custom={load.custom} />}
      </WithSubNav>
      {editing && (
        <EditCiModal
          ci={ci}
          fields={fields}
          custom={load.custom}
          lifecycles={vocab.lifecycles}
          places={load.places}
          teams={load.teams}
          onClose={() => setEditing(false)}
          onSaved={() => {
            setEditing(false);
            reload();
          }}
        />
      )}
    </Page>
  );
}

function useLedgerFacts(ci: Ci, custom: CustomField[] = []): Fact[] {
  const { t, i18n } = useTranslation();
  const mode = useNameMode();
  const when = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' });
  const none = <span className="muted">—</span>;
  const facts: Fact[] = [
    { key: 'name', label: t('cis.columns.name'), value: ci.name },
    { key: 'lifecycle', label: t('cis.columns.lifecycle'), value: t(`lifecycles.${ci.lifecycle}`) },
    { key: 'site', label: t('cis.columns.site'), value: pickName(ci.place_name, ci.place_name_local, mode) ?? none },
    { key: 'owner', label: t('cis.columns.owner'), value: ci.owner_team_name ?? none },
    { key: 'created', label: t('ci.created'), value: when.format(new Date(ci.created_at)) },
    { key: 'updated', label: t('cis.columns.updated'), value: when.format(new Date(ci.updated_at)) },
  ];
  if (ci.retired_at) {
    facts.push({ key: 'retired', label: t('ci.retired'), value: when.format(new Date(ci.retired_at)) });
  }
  for (const f of custom) {
    const v = ci.custom[f.key];
    facts.push({ key: `custom.${f.key}`, label: f.label, value: v === undefined ? none : String(v) });
  }
  return facts;
}

function OverviewPart({
  data,
  onEdit,
  goTo,
}: {
  data: Data;
  onEdit?: () => void;
  goTo: (p: Part) => void;
}) {
  const { t } = useTranslation();
  const facts = useLedgerFacts(data.ci);
  return (
    <div className="ci-cards">
      <Card
        title={t('ci.ledger')}
        actions={
          onEdit && (
            <Button type="button" variant="ghost" onClick={onEdit}>
              {t('actions.edit')}
            </Button>
          )
        }
      >
        <Facts items={facts.filter((f) => ['site', 'owner', 'lifecycle'].includes(f.key))} />
      </Card>
      <Card
        title={t('ci.observed')}
        actions={
          <Button type="button" variant="ghost" onClick={() => goTo('sources')}>
            {t('nav.sources')}
          </Button>
        }
      >
        <ObservedSummary observations={data.observations} />
      </Card>
      <Card
        title={t('nav.services')}
        actions={
          onEdit && (
            <Button type="button" variant="ghost" onClick={() => goTo('services')}>
              {t('actions.edit')}
            </Button>
          )
        }
      >
        {data.memberOf.length === 0 ? (
          <p className="muted">{t('ci.noService')}</p>
        ) : (
          <Facts
            items={data.memberOf.map((s) => ({
              key: s.id,
              label: <Link to={`/services?tier=${s.tier}&id=${s.id}`}>{s.name}</Link>,
              value: t(`criticality.${s.criticality}`),
            }))}
          />
        )}
      </Card>
    </div>
  );
}

function LedgerPart({ data }: { data: Data }) {
  const { t } = useTranslation();
  const facts = useLedgerFacts(data.ci, data.custom);
  return (
    <>
      <Card title={t('ci.ledger')}>
        <Facts items={facts} />
      </Card>
      <Card title={t('ci.observed')}>
        <ObservedSummary observations={data.observations} />
      </Card>
    </>
  );
}

/** Each source's one-line view of the item, tagged with the source and how fresh it is. */
function ObservedSummary({ observations }: { observations: Observation[] }) {
  const { t } = useTranslation();
  if (observations.length === 0) {
    return <EmptyState text={t('ci.noSource')} action={<Link to="/sources">{t('nav.sources')}</Link>} />;
  }
  return (
    <Facts
      items={observations.map((o) => ({
        key: o.source_id + o.external_id,
        label: <SourceTag o={o} />,
        value:
          (o.protection
            ? [t(`protections.${o.protection}`), ...(o.policies ?? [])]
            : [o.vendor, o.model, o.serials.join(', '), o.primary_ip]
          )
            .filter(Boolean)
            .join(' · ') || '—',
      }))}
    />
  );
}

/** "Yagra · 6 minutes ago": an observed value is never shown without where and when (ADR-010). */
function SourceTag({ o }: { o: Observation }) {
  const { t, i18n } = useTranslation();
  const at = o.gone_at
    ? t('ci.goneSince', { when: ago(new Date(o.gone_at), new Date(), i18n.language) })
    : ago(new Date(o.last_seen), new Date(), i18n.language);
  return (
    <>
      {o.source_name} · <span className="muted">{at}</span>
    </>
  );
}

function SourcesPart({ observations }: { observations: Observation[] }) {
  const { t, i18n } = useTranslation();
  if (observations.length === 0) {
    return <EmptyState text={t('ci.noSource')} action={<Link to="/sources">{t('nav.sources')}</Link>} />;
  }
  const when = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' });
  const or = (v: string | null) => v || '—';
  return (
    <div className="ci-cards">
      {observations.map((o) => (
        <Card key={o.source_id + o.external_id} title={<SourceTag o={o} />}>
          <Facts
            items={[
              { key: 'host', label: t('observed.hostname'), value: or(o.hostname) },
              // A published host name has a WAF's word on it, and none of a machine's facts.
              ...(o.protection
                ? [
                    { key: 'protection', label: t('observed.protection'), value: t(`protections.${o.protection}`) },
                    {
                      key: 'configurations',
                      label: t('observed.configurations'),
                      value: or(
                        (o.configurations ?? [])
                          .map((c) => (c.version === null ? c.name : `${c.name} v${c.version}`))
                          .join(', '),
                      ),
                    },
                    { key: 'policies', label: t('observed.policies'), value: or((o.policies ?? []).join(', ')) },
                  ]
                : [
                    { key: 'vendor', label: t('observed.vendor'), value: or(o.vendor) },
                    { key: 'model', label: t('observed.model'), value: or(o.model) },
                    {
                      key: 'serials',
                      label: t('observed.serials'),
                      value: <span className="mono">{or(o.serials.join(', '))}</span>,
                    },
                    { key: 'os', label: t('observed.os'), value: or([o.os, o.os_version].filter(Boolean).join(' ')) },
                    { key: 'ip', label: t('observed.ip'), value: <span className="mono">{or(o.primary_ip)}</span> },
                    { key: 'site', label: t('observed.placeHint'), value: or(o.place_hint) },
                  ]),
              { key: 'first', label: t('observed.firstSeen'), value: when.format(new Date(o.first_seen)) },
              { key: 'link', label: t('observed.linked'), value: t(`observed.rules.${o.rule ?? o.linked_by}`) },
            ]}
          />
        </Card>
      ))}
    </div>
  );
}

function ServicesPart({ data, onChanged }: { data: Data; onChanged: () => void }) {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [pick, setPick] = useState('');
  const [error, setError] = useState<string | null>(null);
  const mine = new Set(data.memberOf.filter((s) => s.relation === 'member').map((s) => s.id));
  // A CI goes into an application or a platform; it reaches business services through them.
  const candidates = data.services.filter((s) => takesMembers(s.tier) && !mine.has(s.id));

  const act = async (fn: () => Promise<void>) => {
    setError(null);
    try {
      await fn();
      setPick('');
      onChanged();
    } catch (e) {
      setError(saveError(e, t).message);
    }
  };

  return (
    <>
      {/* Every kind may join a service; a PC joins one such as "Employee PCs" (ADR-023). */}
      {canEdit && (
        <div className="ci-inline-form">
          <select
            className="field"
            aria-label={t('nav.services')}
            value={pick}
            onChange={(e) => setPick(e.target.value)}
          >
            <option value="">{t('ci.pickService')}</option>
            {candidates.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name} · {t(`tiers.${s.tier}`)}
              </option>
            ))}
          </select>
          <Button type="button" disabled={!pick} onClick={() => void act(() => addMember(pick, data.ci.id))}>
            {t('ci.addToService')}
          </Button>
        </div>
      )}
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <FilteredTable
        id="ci-services"
        rows={data.memberOf}
        rowKey={(s) => s.id}
        columns={[
          {
            key: 'name',
            header: t('cis.columns.name'),
            width: 'minmax(180px, 3fr)',
            cell: (s) => (
              <Link className="dt-link" to={`/services?tier=${s.tier}&id=${s.id}`}>
                {s.name}
              </Link>
            ),
            text: (s) => s.name,
          },
          {
            key: 'relation',
            header: t('ci.relation'),
            width: 'minmax(120px, 1fr)',
            cell: (s) => t(`ci.relations.${s.relation}`),
          },
          { key: 'tier', header: t('services.tier'), width: 'minmax(120px, 1fr)', cell: (s) => t(`tiers.${s.tier}`) },
          {
            key: 'crit',
            header: t('services.criticality'),
            width: 'minmax(120px, 1fr)',
            cell: (s) => t(`criticality.${s.criticality}`),
          },
          {
            key: 'remove',
            header: '',
            width: '120px',
            // Only a direct membership is removed here; one reached through others is changed on
            // the Services screen.
            cell: (s) =>
              canEdit &&
              s.relation === 'member' && (
                <Button type="button" variant="ghost" onClick={() => void act(() => removeMember(s.id, data.ci.id))}>
                  {t('actions.remove')}
                </Button>
              ),
          },
        ]}
        empty={<EmptyState text={t('ci.noService')} />}
      />
    </>
  );
}

function HistoryPart({
  ci,
  places,
  teams,
  custom,
}: {
  ci: Ci;
  places: Place[];
  teams: Team[];
  custom: CustomField[];
}) {
  const { t, i18n } = useTranslation();
  const [rows, setRows] = useState<HistoryEntry[] | null>(null);
  const [failed, setFailed] = useState(false);
  const load = useCallback(() => {
    setFailed(false);
    getCiHistory(ci.id)
      .then(setRows)
      .catch(() => setFailed(true));
  }, [ci.id]);
  useEffect(load, [load]);

  if (failed) {
    return (
      <EmptyState
        text={t('ci.historyFailed')}
        action={
          <Button type="button" onClick={load}>
            {t('actions.retry')}
          </Button>
        }
      />
    );
  }
  const when = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' });
  const names = new Map<string, string>([...places, ...teams].map((x) => [x.id, x.name]));
  const show = (field: string, v: unknown): string => {
    if (v === null || v === undefined) return '—';
    if (field === 'lifecycle') return t(`lifecycles.${String(v)}`);
    if (field === 'place_id' || field === 'owner_team_id') return names.get(String(v)) ?? '—';
    return String(v);
  };
  // A custom field removed since then is named by its key.
  const label = (c: FieldChange) =>
    c.field === 'custom'
      ? (custom.find((f) => f.key === c.key)?.label ?? c.key)
      : t(`ci.fields.${c.field}`);
  const changes = (h: HistoryEntry) =>
    fieldChanges(h.before, h.after)
      .map(
        (c) =>
          `${label(c)}: ${h.action === 'create' ? '' : `${show(c.field, c.before)} → `}${show(c.field, c.after)}`,
      )
      .join(' · ');
  return (
    <FilteredTable
      id="ci-history"
      rows={rows ?? []}
      rowKey={(h) => h.at + h.action}
      columns={[
        { key: 'at', header: t('ci.when'), width: 'minmax(150px, 1fr)', cell: (h) => when.format(new Date(h.at)), sortValue: (h) => h.at },
        { key: 'who', header: t('ci.who'), width: 'minmax(100px, 1fr)', cell: (h) => h.actor },
        {
          key: 'what',
          header: t('ci.changes'),
          width: 'minmax(280px, 3fr)',
          wrap: true,
          cell: (h) => (
            <span>
              {h.action === 'create' && <strong>{t('ci.created')} </strong>}
              {changes(h)}
            </span>
          ),
          text: (h) => `${h.action === 'create' ? `${t('ci.created')} ` : ''}${changes(h)}`,
        },
      ]}
      empty={rows === null ? null : <EmptyState text={t('ci.noHistory')} />}
    />
  );
}
