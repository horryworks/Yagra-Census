// SPDX-License-Identifier: AGPL-3.0-only
// Contracts › Licences (ADR-023): what every contract entitles, in one list — product, how it is
// counted, how many, how many are in use. Gathered from each contract (there is no list endpoint
// of its own; the number of contracts is small).

import { useEffect, useMemo, useState } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { DataTable, type Column } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { FilterChips, FilterCount, FilterSearch } from '../components/ui/ListFilter';
import { filteredEmpty, useListFilter } from '../lib/listFilter';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { ResultCount, TableSpacer, TableToolbar } from '../components/ui/TableToolbar';
import { getContract, listContracts, type Entitlement } from '../services/api';

interface Row extends Entitlement {
  contract_id: string;
  contract_name: string;
}

export function LicencesPage() {
  const { t } = useTranslation();
  const [rows, setRows] = useState<Row[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    listContracts()
      .then((cs) => Promise.all(cs.filter((c) => c.entitlement_count > 0).map((c) => getContract(c.id))))
      .then((ds) => {
        if (!live) return;
        setRows(ds.flatMap((d) => d.entitlements.map((e) => ({ ...e, contract_id: d.id, contract_name: d.name }))));
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [attempt]);

  const num = (n: number | null) => (n === null ? '—' : String(n));
  const columns = useMemo<Column<Row>[]>(
    () => [
      { key: 'product', header: t('contracts.product'), width: 'minmax(200px, 3fr)', cell: (r) => r.product, text: (r) => r.product },
      {
        key: 'contract',
        header: t('licences.contract'),
        width: 'minmax(180px, 2fr)',
        cell: (r) => <Link to={`/contracts/${r.contract_id}`}>{r.contract_name}</Link>,
        text: (r) => r.contract_name,
      },
      {
        key: 'metric',
        header: t('contracts.metric'),
        width: 'minmax(110px, 1fr)',
        cell: (r) => t(`contracts.metrics.${r.metric}`, { defaultValue: r.metric }),
        text: (r) => t(`contracts.metrics.${r.metric}`, { defaultValue: r.metric }),
      },
      { key: 'quantity', header: t('contracts.quantity'), width: 'minmax(90px, 1fr)', cell: (r) => num(r.quantity), text: (r) => num(r.quantity), sortValue: (r) => r.quantity },
      { key: 'inUse', header: t('contracts.inUse'), width: 'minmax(90px, 1fr)', cell: (r) => num(r.in_use), text: (r) => num(r.in_use), sortValue: (r) => r.in_use },
      {
        key: 'ends',
        header: t('contracts.endsOn'),
        width: 'minmax(110px, 1fr)',
        cell: (r) => <span className="mono">{r.ends_on ?? '—'}</span>,
        text: (r) => r.ends_on,
      },
    ],
    [t],
  );
  const list = useListFilter(columns, rows ?? []);

  return (
    <Page layout="list">
      <PageHeader title={t('nav.items.licences')} />
      {failed ? (
        <EmptyState
          text={t('licences.failed')}
          action={
            <Button type="button" onClick={() => setAttempt((a) => a + 1)}>
              {t('actions.retry')}
            </Button>
          }
        />
      ) : (
        <>
          <TableToolbar>
            <FilterSearch list={list} />
            <FilterChips list={list} />
            <TableSpacer />
            {rows && (
              <FilterCount list={list}>
                <ResultCount text={<Trans i18nKey="licences.count" count={rows.length} components={{ b: <strong /> }} />} />
              </FilterCount>
            )}
          </TableToolbar>
          <DataTable
            id="licences"
            columns={columns}
            rows={list.rows}
            rowKey={(r) => r.id}
            filter={list.table}
            empty={
              rows === null
                ? null
                : filteredEmpty(list, <EmptyState text={t('licences.empty')} action={<Link to="/sources">{t('nav.items.sources')}</Link>} />, t)
            }
          />
        </>
      )}
    </Page>
  );
}
