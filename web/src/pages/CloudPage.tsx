// SPDX-License-Identifier: AGPL-3.0-only
// Cloud (ADR-023): one tab per provider in the top row, and inside, Resources and Accounts. A VM in
// a public cloud is listed here only, never under Devices › Virtual machines.
//
// No cloud source exists yet (ADR-020 sets the order: GCP first), so both lists are empty and say
// so. The columns are the ones the mock drew, named in each provider's own words, so the screen is
// ready for the first source.

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { DataTable, type Column } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { FilterChips, FilterSearch } from '../components/ui/ListFilter';
import { useListFilter } from '../lib/listFilter';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { Segmented } from '../components/ui/Segmented';
import { TableSpacer, TableToolbar } from '../components/ui/TableToolbar';

export type Provider = 'aws' | 'gcp' | 'azure' | 'huawei';
type Pane = 'resources' | 'accounts';

/** A cloud row as the first source will send it. Nothing fills it yet. */
interface CloudRow {
  id: string;
}

export function CloudPage({ provider }: { provider: Provider }) {
  const { t } = useTranslation();
  const [pane, setPane] = useState<Pane>('resources');
  const unit = t(`cloud.unit.${provider}`);
  const keys =
    pane === 'resources'
      ? ['name', 'type', 'unit', 'region', 'tags', 'services', 'lastSeen']
      : ['unit', 'unitId', 'parent', 'resources', 'owner', 'lastSeen'];
  const columns: Column<CloudRow>[] = keys.map((k) => ({
    key: k,
    header: k === 'unit' ? unit : k === 'unitId' ? t('cloud.unitId', { unit }) : k === 'parent' ? t(`cloud.parent.${provider}`) : t(`cloud.columns.${k}`),
    width: 'minmax(120px, 1fr)',
    cell: () => null,
    text: () => '',
  }));
  const list = useListFilter(columns, [] as CloudRow[]);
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
        <FilterSearch list={list} />
        <FilterChips list={list} />
        <TableSpacer />
      </TableToolbar>
      <DataTable
        id={`cloud-${provider}-${pane}`}
        columns={columns}
        rows={list.rows}
        rowKey={(r) => r.id}
        filter={list.table}
        empty={
          <EmptyState
            text={t(`cloud.empty.${pane}`, { provider: t(`nav.items.${provider}`) })}
            action={<Link to="/sources">{t('nav.items.sources')}</Link>}
          />
        }
      />
    </Page>
  );
}
