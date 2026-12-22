// SPDX-License-Identifier: AGPL-3.0-only
// Services in three tiers (ADR-012): Business services, Applications and Platforms, one tab
// each. A tier lists only its own services; the selected one shows what supports it (one tier
// down), what it supports (one tier up) and, below the business tier, the configuration items
// it runs on. The tier and the selection are in the URL (`?tier=&id=`).

import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Card } from '../components/ui/Card';
import { Chip, ChipRow } from '../components/ui/Chip';
import { FilteredTable } from '../components/ui/FilteredTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Facts } from '../components/ui/Facts';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { Tabs } from '../components/ui/Tabs';
import { SplitPane } from '../components/ui/SplitPane';
import { TreeList } from '../components/ui/TreeList';
import { saveError } from '../lib/ciForm';
import { pickName, useNameMode } from '../lib/nameMode';
import { TIERS, isTier, takesMembers, tierAbove, tierBelow, type Tier } from '../lib/serviceTiers';
import {
  addDependency,
  addMember,
  listAllCis,
  listMembers,
  listServices,
  listTeams,
  removeDependency,
  removeMember,
  type Ci,
  type Service,
  type ServiceMember,
  type Team,
} from '../services/api';
import { ServiceModal } from './ServiceModal';
import './CiDetailPage.css';
import './TwoPane.css';
import { useCan } from '../components/shell/sessionContext';

export function ServicesPage() {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [params, setParams] = useSearchParams();
  const [services, setServices] = useState<Service[] | null>(null);
  const [teams, setTeams] = useState<Team[]>([]);
  const [failed, setFailed] = useState(false);
  const [modal, setModal] = useState<'add' | 'edit' | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    Promise.all([listServices(), listTeams()])
      .then(([s, tm]) => {
        if (!live) return;
        setServices(s);
        setTeams(tm);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [attempt]);

  // Every item, for the members' picker: read when first asked for, then kept while the page is open.
  const items = useRef<Promise<Ci[]> | null>(null);
  const allItems = useCallback(() => {
    items.current ??= listAllCis().catch((e: unknown) => {
      items.current = null;
      throw e;
    });
    return items.current;
  }, []);

  const asked = params.get('tier');
  // A link may name the service alone (the cloud lists do): its own tier's tab is the one to open.
  const named = services?.find((s) => s.id === params.get('id'))?.tier;
  const tier: Tier = isTier(asked) ? asked : isTier(named) ? named : 'business';
  const inTier = (services ?? []).filter((s) => s.tier === tier);
  const selectedId = params.get('id') ?? inTier[0]?.id ?? null;
  const selected = inTier.find((s) => s.id === selectedId) ?? null;
  const select = (id: string) => setParams({ tier, id }, { replace: true });
  const reload = () => setAttempt((a) => a + 1);

  const addButton = canEdit ? (
    <Button type="button" variant="primary" onClick={() => setModal('add')}>
      {t(`services.add.${tier}`)}
    </Button>
  ) : undefined;

  let body;
  if (failed) {
    body = (
      <EmptyState
        text={t('services.failed')}
        action={
          <Button type="button" onClick={reload}>
            {t('actions.retry')}
          </Button>
        }
      />
    );
  } else if (services && inTier.length === 0) {
    body = <EmptyState text={t(`services.empty.${tier}`)} action={addButton} />;
  } else if (services) {
    body = (
      <SplitPane
        storageKey="census.services.treeWidth"
        handleLabel={t('split.resize')}
        left={
          <Card title={t(`services.tabs.${tier}`)}>
          <TreeList
            label={t(`services.tabs.${tier}`)}
            storageKey="census.services.treeClosed"
            nodes={inTier.map((s) => ({ ...s, parent_id: null }))}
            selected={selectedId}
            onSelect={select}
            render={(s) => (
              <>
                <span className="two-pane-grow" title={s.name}>
                  {s.name}
                </span>
                <span className="muted">{t(`criticality.${s.criticality}`)}</span>
              </>
            )}
          />
          </Card>
        }
        right={
          selected && (
          <ServiceDetail
            key={selected.id}
            service={selected}
            services={services}
            allItems={allItems}
            onEdit={() => setModal('edit')}
            onChanged={reload}
          />
          )
        }
      />
    );
  }

  return (
    <Page layout="sections">
      <PageHeader title={t('nav.services')} actions={inTier.length > 0 && addButton} />
      <Tabs
        label={t('services.tiersLabel')}
        tabs={TIERS.map((x) => ({
          key: x,
          label: t(`services.tabs.${x}`),
          count: services ? services.filter((s) => s.tier === x).length : undefined,
        }))}
        current={tier}
        onSelect={(k) => setParams({ tier: k }, { replace: true })}
      />
      {body}
      {modal && services && (
        <ServiceModal
          tier={tier}
          teams={teams}
          service={modal === 'edit' ? (selected ?? undefined) : undefined}
          onClose={() => setModal(null)}
          onSaved={(s) => {
            setModal(null);
            select(s.id);
            reload();
          }}
        />
      )}
    </Page>
  );
}

function ServiceDetail({
  service,
  services,
  allItems,
  onEdit,
  onChanged,
}: {
  service: Service;
  services: Service[];
  allItems: () => Promise<Ci[]>;
  onEdit: () => void;
  onChanged: () => void;
}) {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [error, setError] = useState<string | null>(null);
  const names = new Map(services.map((s) => [s.id, s.name]));
  const below = tierBelow(service.tier);
  const above = tierAbove(service.tier);

  const act = async (fn: () => Promise<void>) => {
    setError(null);
    try {
      await fn();
      onChanged();
    } catch (e) {
      setError(saveError(e, t).message);
    }
  };

  return (
    <div className="two-pane-detail">
      <Card
        title={service.name}
        actions={
          canEdit && (
            <Button type="button" variant="ghost" onClick={onEdit}>
              {t('actions.edit')}
            </Button>
          )
        }
      >
        <Facts
          items={[
            { key: 'tier', label: t('services.tier'), value: t(`tiers.${service.tier}`) },
            { key: 'crit', label: t('services.criticality'), value: t(`criticality.${service.criticality}`) },
            { key: 'owner', label: t('cis.columns.owner'), value: service.owner_team_name ?? '—' },
          ]}
        />
      </Card>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      {below && (
        <LinkCard
          title={t('services.supportedBy')}
          linked={service.supported_by}
          choices={services.filter((s) => s.tier === below && !service.supported_by.includes(s.id))}
          pickLabel={t(`services.pick.${below}`)}
          names={names}
          tierOf={below}
          onAdd={(id) => void act(() => addDependency(service.id, id))}
          onRemove={(id) => void act(() => removeDependency(service.id, id))}
        />
      )}
      {above && (
        <LinkCard
          title={t('services.supports')}
          linked={service.supports}
          choices={services.filter((s) => s.tier === above && !service.supports.includes(s.id))}
          pickLabel={t(`services.pick.${above}`)}
          names={names}
          tierOf={above}
          onAdd={(id) => void act(() => addDependency(id, service.id))}
          onRemove={(id) => void act(() => removeDependency(id, service.id))}
        />
      )}
      {takesMembers(service.tier) && (
        <Members service={service} allItems={allItems} onChanged={onChanged} />
      )}
    </div>
  );
}

/** The services on one side of this one (what supports it, or what it supports), each a link to
 *  its own tab, with a picker to add one and a ✕ to remove one. */
function LinkCard({
  title,
  linked,
  choices,
  pickLabel,
  names,
  tierOf,
  onAdd,
  onRemove,
}: {
  title: string;
  linked: string[];
  choices: Service[];
  pickLabel: string;
  names: Map<string, string>;
  tierOf: Tier;
  onAdd: (id: string) => void;
  onRemove: (id: string) => void;
}) {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [pick, setPick] = useState('');
  return (
    <Card title={title}>
      {canEdit && (
      <div className="ci-inline-form">
        <select className="field" aria-label={pickLabel} value={pick} onChange={(e) => setPick(e.target.value)}>
          <option value="">{pickLabel}</option>
          {choices.map((s) => (
            <option key={s.id} value={s.id}>
              {s.name}
            </option>
          ))}
        </select>
        <Button
          type="button"
          disabled={!pick}
          onClick={() => {
            onAdd(pick);
            setPick('');
          }}
        >
          {t('actions.addShort')}
        </Button>
      </div>
      )}
      {linked.length > 0 && (
        <ChipRow>
          {linked.map((id) => (
            <Chip key={id}>
              <Link to={`/services?tier=${tierOf}&id=${id}`}>{names.get(id) ?? '—'}</Link>
              {canEdit && (
                <button
                  type="button"
                  className="chip-remove"
                  aria-label={t('services.unlink', { name: names.get(id) ?? '' })}
                  onClick={() => onRemove(id)}
                >
                  ✕
                </button>
              )}
            </Chip>
          ))}
        </ChipRow>
      )}
    </Card>
  );
}

function Members({
  service,
  allItems,
  onChanged,
}: {
  service: Service;
  allItems: () => Promise<Ci[]>;
  onChanged: () => void;
}) {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const mode = useNameMode();
  const [members, setMembers] = useState<ServiceMember[] | null>(null);
  const [cis, setCis] = useState<Ci[]>([]);
  const [pick, setPick] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    listMembers(service.id)
      .then((m) => {
        if (live) setMembers(m);
      })
      .catch(() => {
        if (live) setError(t('errors.unreachable'));
      });
    return () => {
      live = false;
    };
  }, [service.id, attempt, t]);

  // What may be added: every item, so it is read apart from the members, once, and only for
  // someone who can add.
  useEffect(() => {
    if (!canEdit) return;
    let live = true;
    allItems()
      .then((all) => {
        if (live) setCis(all);
      })
      .catch(() => {
        if (live) setError(t('errors.unreachable'));
      });
    return () => {
      live = false;
    };
  }, [allItems, canEdit, t]);

  const memberIds = new Set(members?.map((m) => m.id));
  // Every kind may join, a PC included (ADR-023).
  const choices = cis.filter((c) => !memberIds.has(c.id));
  const act = async (fn: () => Promise<void>) => {
    setError(null);
    try {
      await fn();
      setPick('');
      setAttempt((a) => a + 1);
      onChanged();
    } catch (e) {
      setError(saveError(e, t).message);
    }
  };

  return (
    <Card title={t('services.members')}>
      {canEdit && (
        <div className="ci-inline-form">
          <select
            className="field"
            aria-label={t('services.members')}
            value={pick}
            onChange={(e) => setPick(e.target.value)}
          >
            <option value="">{t('services.pickCi')}</option>
            {choices.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name} · {t(`kinds.${c.kind}`)}
              </option>
            ))}
          </select>
          <Button type="button" disabled={!pick} onClick={() => void act(() => addMember(service.id, pick))}>
            {t('actions.addShort')}
          </Button>
        </div>
      )}
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <FilteredTable
        id="service-members"
        rows={members ?? []}
        rowKey={(m) => m.id}
        columns={[
          {
            key: 'name',
            header: t('cis.columns.name'),
            width: 'minmax(160px, 2fr)',
            cell: (m) => (
              <Link className="dt-link" to={`/cis/${m.id}`}>
                {m.name}
              </Link>
            ),
            text: (m) => m.name,
          },
          { key: 'kind', header: t('cis.columns.kind'), width: 'minmax(120px, 1fr)', cell: (m) => t(`kinds.${m.kind}`) },
          { key: 'site', header: t('cis.columns.site'), width: 'minmax(120px, 1fr)', cell: (m) => pickName(m.place_name, m.place_name_local, mode) ?? '—' },
          {
            key: 'remove',
            header: '',
            width: '110px',
            cell: (m) =>
              canEdit && (
                <Button type="button" variant="ghost" onClick={() => void act(() => removeMember(service.id, m.id))}>
                  {t('actions.remove')}
                </Button>
              ),
          },
        ]}
        empty={members === null ? null : <EmptyState text={t('services.noMembers')} />}
      />
    </Card>
  );
}
