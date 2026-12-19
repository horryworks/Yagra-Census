// SPDX-License-Identifier: AGPL-3.0-only
// Services: the catalogue as a tree (business → application → technical), and the selected
// service with what it depends on, what depends on it, and the configuration items that make it
// up. The selection is in the URL (`?id=`).

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Card } from '../components/ui/Card';
import { Chip, ChipRow } from '../components/ui/Chip';
import { DataTable } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Facts } from '../components/ui/Facts';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { TreeList } from '../components/ui/TreeList';
import { saveError } from '../lib/ciForm';
import {
  addDependency,
  addMember,
  listCis,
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

export function ServicesPage() {
  const { t } = useTranslation();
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

  const selectedId = params.get('id') ?? services?.[0]?.id ?? null;
  const selected = services?.find((s) => s.id === selectedId) ?? null;
  const select = (id: string) => setParams({ id }, { replace: true });
  const reload = () => setAttempt((a) => a + 1);
  const addButton = (
    <Button type="button" variant="primary" onClick={() => setModal('add')}>
      {t('services.add')}
    </Button>
  );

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
  } else if (services && services.length === 0) {
    body = <EmptyState text={t('services.empty')} action={addButton} />;
  } else if (services) {
    body = (
      <div className="two-pane">
        <Card title={t('services.tree')}>
          <TreeList
            label={t('services.tree')}
            nodes={services}
            selected={selectedId}
            onSelect={select}
            render={(s) => (
              <>
                <span className="muted">{t(`tiers.${s.tier}`)}</span>
                <span className="two-pane-grow">{s.name}</span>
                <span className="muted">{t(`criticality.${s.criticality}`)}</span>
              </>
            )}
          />
        </Card>
        {selected && (
          <ServiceDetail
            key={selected.id}
            service={selected}
            services={services}
            onEdit={() => setModal('edit')}
            onChanged={reload}
          />
        )}
      </div>
    );
  }

  return (
    <Page layout="sections">
      <PageHeader title={t('nav.services')} actions={services && services.length > 0 && addButton} />
      {body}
      {modal && services && (
        <ServiceModal
          services={services}
          teams={teams}
          service={modal === 'edit' ? (selected ?? undefined) : undefined}
          parentId={modal === 'add' ? selectedId : undefined}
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
  onEdit,
  onChanged,
}: {
  service: Service;
  services: Service[];
  onEdit: () => void;
  onChanged: () => void;
}) {
  const { t } = useTranslation();
  const [members, setMembers] = useState<ServiceMember[] | null>(null);
  const [cis, setCis] = useState<Ci[]>([]);
  const [pickDep, setPickDep] = useState('');
  const [pickCi, setPickCi] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    Promise.all([listMembers(service.id), listCis({ limit: 500 })])
      .then(([m, page]) => {
        if (!live) return;
        setMembers(m);
        setCis(page.items);
      })
      .catch(() => {
        if (live) setError(t('errors.unreachable'));
      });
    return () => {
      live = false;
    };
  }, [service.id, attempt, t]);

  const names = new Map(services.map((s) => [s.id, s.name]));
  const parent = service.parent_id ? names.get(service.parent_id) : undefined;
  const dependedOnBy = services.filter((s) => s.depends_on.includes(service.id));
  const memberIds = new Set(members?.map((m) => m.id));
  // A PC belongs to a person, not to a service (ADR-002).
  const ciChoices = cis.filter((c) => c.kind !== 'pc' && !memberIds.has(c.id));
  const depChoices = services.filter((s) => s.id !== service.id && !service.depends_on.includes(s.id));

  const act = async (fn: () => Promise<void>, refreshList: boolean) => {
    setError(null);
    try {
      await fn();
      setPickCi('');
      setPickDep('');
      setAttempt((a) => a + 1);
      if (refreshList) onChanged();
    } catch (e) {
      setError(saveError(e, t).message);
    }
  };

  return (
    <div className="two-pane-detail">
      <Card
        title={service.name}
        actions={
          <Button type="button" variant="ghost" onClick={onEdit}>
            {t('actions.edit')}
          </Button>
        }
      >
        <Facts
          items={[
            { key: 'tier', label: t('services.tier'), value: t(`tiers.${service.tier}`) },
            { key: 'crit', label: t('services.criticality'), value: t(`criticality.${service.criticality}`) },
            { key: 'owner', label: t('cis.columns.owner'), value: service.owner_team_name ?? '—' },
            { key: 'parent', label: t('places.parent'), value: parent ?? '—' },
            {
              key: 'by',
              label: t('services.dependedOnBy'),
              value: dependedOnBy.length ? dependedOnBy.map((s) => s.name).join(', ') : '—',
            },
          ]}
        />
      </Card>
      <Card title={t('services.dependsOn')}>
        <div className="ci-inline-form">
          <select
            className="field"
            aria-label={t('services.dependsOn')}
            value={pickDep}
            onChange={(e) => setPickDep(e.target.value)}
          >
            <option value="">{t('ci.pickService')}</option>
            {depChoices.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
          <Button
            type="button"
            disabled={!pickDep}
            onClick={() => void act(() => addDependency(service.id, pickDep), true)}
          >
            {t('actions.addShort')}
          </Button>
        </div>
        {service.depends_on.length > 0 && (
          <ChipRow>
            {service.depends_on.map((d) => (
              <Chip key={d}>
                {names.get(d) ?? '—'}
                <button
                  type="button"
                  className="chip-remove"
                  aria-label={t('services.removeDependency', { name: names.get(d) ?? '' })}
                  onClick={() => void act(() => removeDependency(service.id, d), true)}
                >
                  ✕
                </button>
              </Chip>
            ))}
          </ChipRow>
        )}
      </Card>
      <Card title={t('services.members')}>
        <div className="ci-inline-form">
          <select
            className="field"
            aria-label={t('services.members')}
            value={pickCi}
            onChange={(e) => setPickCi(e.target.value)}
          >
            <option value="">{t('services.pickCi')}</option>
            {ciChoices.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name} · {t(`kinds.${c.kind}`)}
              </option>
            ))}
          </select>
          <Button
            type="button"
            disabled={!pickCi}
            onClick={() => void act(() => addMember(service.id, pickCi), true)}
          >
            {t('actions.addShort')}
          </Button>
        </div>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <DataTable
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
            },
            { key: 'kind', header: t('cis.columns.kind'), width: 'minmax(120px, 1fr)', cell: (m) => t(`kinds.${m.kind}`) },
            { key: 'site', header: t('cis.columns.site'), width: 'minmax(120px, 1fr)', cell: (m) => m.place_name ?? '—' },
            {
              key: 'lifecycle',
              header: t('cis.columns.lifecycle'),
              width: 'minmax(90px, 1fr)',
              cell: (m) => t(`lifecycles.${m.lifecycle}`),
            },
            {
              key: 'remove',
              header: '',
              width: '110px',
              cell: (m) => (
                <Button type="button" variant="ghost" onClick={() => void act(() => removeMember(service.id, m.id), true)}>
                  {t('actions.remove')}
                </Button>
              ),
            },
          ]}
          empty={members === null ? null : <EmptyState text={t('services.noMembers')} />}
        />
      </Card>
    </div>
  );
}
