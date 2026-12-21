// SPDX-License-Identifier: AGPL-3.0-only
// Cloud (ADR-023): one tab per provider in the top row, and inside, Resources and Accounts. A VM in
// a public cloud is listed here only, never under Devices › Virtual machines.
//
// The rows are what the cloud sources see (ADR-024); every field is the cloud's, so nothing here is
// edited. A resource links to its CI once matching has made or found one.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Chip, ChipRow } from '../components/ui/Chip';
import { DataTable, type Column } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { FilterChips, FilterSearch } from '../components/ui/ListFilter';
import { filteredEmpty, useListFilter } from '../lib/listFilter';
import { ago } from '../lib/freshness';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { Segmented } from '../components/ui/Segmented';
import { TableSpacer, TableToolbar } from '../components/ui/TableToolbar';
import { listCloudAccounts, listCloudResources, type CloudAccount, type CloudResource } from '../services/api';

export type Provider = 'aws' | 'gcp' | 'azure' | 'huawei';
type Pane = 'resources' | 'accounts';

function tagText(tags: Record<string, unknown>): string[] {
  return Object.entries(tags).map(([k, v]) => (v === '' || v === null ? k : `${k}=${String(v)}`));
}

export function CloudPage({ provider }: { provider: Provider }) {
  const { t, i18n } = useTranslation();
  const [pane, setPane] = useState<Pane>('resources');
  const [resources, setResources] = useState<CloudResource[] | null>(null);
  const [accounts, setAccounts] = useState<CloudAccount[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    setResources(null);
    setAccounts(null);
    Promise.all([listCloudResources(provider), listCloudAccounts(provider)])
      .then(([r, a]) => {
        if (!live) return;
        setResources(r);
        setAccounts(a);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [provider, attempt]);

  const now = new Date();
  const unit = t(`cloud.unit.${provider}`);
  const resourceColumns: Column<CloudResource>[] = [
    {
      key: 'name',
      header: t('cloud.columns.name'),
      width: 'minmax(180px, 2fr)',
      cell: (r) => (r.ci_id ? <Link to={`/cis/${r.ci_id}`}>{r.name ?? '—'}</Link> : (r.name ?? '—')),
      text: (r) => r.name,
    },
    {
      key: 'type',
      header: t('cloud.columns.type'),
      width: 'minmax(160px, 1.5fr)',
      cell: (r) => <span className="mono">{r.resource_type ?? '—'}</span>,
      text: (r) => r.resource_type,
    },
    {
      key: 'unit',
      header: unit,
      width: 'minmax(140px, 1fr)',
      cell: (r) => r.account_name ?? r.account ?? '—',
      text: (r) => r.account_name ?? r.account,
    },
    {
      key: 'region',
      header: t('cloud.columns.region'),
      width: 'minmax(110px, 1fr)',
      cell: (r) => (r.region ? (r.zone ? `${r.region} · ${r.zone}` : r.region) : '—'),
      text: (r) => r.region,
    },
    {
      key: 'tags',
      header: t('cloud.columns.tags'),
      width: 'minmax(160px, 2fr)',
      cell: (r) => {
        const tags = tagText(r.tags);
        return tags.length === 0 ? (
          <span className="muted">—</span>
        ) : (
          <ChipRow>
            {tags.map((x) => (
              <Chip key={x}>{x}</Chip>
            ))}
          </ChipRow>
        );
      },
      text: (r) => tagText(r.tags).join(' '),
    },
    {
      key: 'services',
      header: t('cloud.columns.services'),
      width: 'minmax(140px, 1.5fr)',
      cell: (r) =>
        r.services.length === 0 ? (
          <span className="muted">—</span>
        ) : (
          <ChipRow>
            {r.services.map((s) => (
              <Chip key={s.id}>
                <Link to={`/services?id=${s.id}`}>{s.name}</Link>
              </Chip>
            ))}
          </ChipRow>
        ),
      text: (r) => r.services.map((s) => s.name).join(' '),
    },
    {
      key: 'lastSeen',
      header: t('cloud.columns.lastSeen'),
      width: 'minmax(110px, 1fr)',
      cell: (r) => ago(new Date(r.last_seen), now, i18n.language),
      text: (r) => ago(new Date(r.last_seen), now, i18n.language),
      sortValue: (r) => r.last_seen,
    },
  ];
  const accountColumns: Column<CloudAccount>[] = [
    {
      key: 'unit',
      header: unit,
      width: 'minmax(180px, 2fr)',
      cell: (a) => a.name ?? <span className="muted">—</span>,
      text: (a) => a.name,
    },
    {
      key: 'unitId',
      header: t('cloud.unitId', { unit }),
      width: 'minmax(180px, 2fr)',
      cell: (a) => <span className="mono">{a.account}</span>,
      text: (a) => a.account,
    },
    {
      key: 'resources',
      header: t('cloud.columns.resources'),
      width: 'minmax(100px, 1fr)',
      cell: (a) => a.resources,
      text: (a) => String(a.resources),
      sortValue: (a) => a.resources,
    },
    {
      key: 'lastSeen',
      header: t('cloud.columns.lastSeen'),
      width: 'minmax(110px, 1fr)',
      cell: (a) => ago(new Date(a.last_seen), now, i18n.language),
      text: (a) => ago(new Date(a.last_seen), now, i18n.language),
      sortValue: (a) => a.last_seen,
    },
  ];
  const resourceList = useListFilter(resourceColumns, resources ?? []);
  const accountList = useListFilter(accountColumns, accounts ?? []);
  const loaded = pane === 'resources' ? resources : accounts;
  const empty = failed ? (
    <EmptyState
      text={t('errors.unreachable')}
      action={
        <Button type="button" onClick={() => setAttempt((a) => a + 1)}>
          {t('actions.retry')}
        </Button>
      }
    />
  ) : loaded === null ? null : (
    <EmptyState
      text={t(`cloud.empty.${pane}`, { provider: t(`nav.items.${provider}`), source: t(`cloud.sourceOf.${provider}`) })}
      action={<Link to="/sources">{t('nav.items.sources')}</Link>}
    />
  );

  return (
    <Page layout="list">
      <PageHeader title={t(`nav.items.${provider}`)} />
      <TableToolbar>
        <Segmented
          label={t(`nav.items.${provider}`)}
          value={pane}
          options={[
            { value: 'resources', label: t('cloud.resources') },
            { value: 'accounts', label: t('cloud.accounts') },
          ]}
          onChange={setPane}
        />
        {pane === 'resources' ? (
          <>
            <FilterSearch list={resourceList} />
            <FilterChips list={resourceList} />
          </>
        ) : (
          <>
            <FilterSearch list={accountList} />
            <FilterChips list={accountList} />
          </>
        )}
        <TableSpacer />
      </TableToolbar>
      {pane === 'resources' ? (
        <DataTable
          id={`cloud-${provider}-resources`}
          columns={resourceColumns}
          rows={resourceList.rows}
          rowKey={(r) => r.id}
          filter={resourceList.table}
          empty={filteredEmpty(resourceList, empty, t)}
        />
      ) : (
        <DataTable
          id={`cloud-${provider}-accounts`}
          columns={accountColumns}
          rows={accountList.rows}
          rowKey={(a) => a.account}
          filter={accountList.table}
          empty={filteredEmpty(accountList, empty, t)}
        />
      )}
    </Page>
  );
}
