// SPDX-License-Identifier: AGPL-3.0-only
// IPAM › IP addresses (ADR-023): every address in one list, beside the prefix tree under Prefixes.
// Editing stays on the prefix's page, where an address is added within its prefix.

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
import { listAddresses, type IpAddress } from '../services/api';
import { RecordSourceTag } from './RecordSource';

export function AddressesPage() {
  const { t } = useTranslation();
  const [rows, setRows] = useState<IpAddress[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    listAddresses()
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

  const columns = useMemo<Column<IpAddress>[]>(
    () => [
      {
        key: 'address',
        header: t('ipam.address'),
        width: 'minmax(180px, 2fr)',
        cell: (a) => <span className="mono">{`${a.address}/${a.prefix_length}`}</span>,
        text: (a) => `${a.address}/${a.prefix_length}`,
      },
      { key: 'vrf', header: t('ipam.vrf'), width: 'minmax(90px, 1fr)', cell: (a) => a.vrf ?? '—', text: (a) => a.vrf },
      {
        key: 'dns',
        header: t('ipam.dnsName'),
        width: 'minmax(160px, 2fr)',
        cell: (a) => <span className="mono">{a.dns_name ?? '—'}</span>,
        text: (a) => a.dns_name,
      },
      {
        key: 'ci',
        header: t('ipam.assignedTo'),
        width: 'minmax(140px, 2fr)',
        cell: (a) => (a.ci_id ? <Link to={`/cis/${a.ci_id}`}>{a.ci_name}</Link> : '—'),
        text: (a) => a.ci_name,
      },
      {
        key: 'status',
        header: t('ipam.status'),
        width: 'minmax(100px, 1fr)',
        cell: (a) => t(`ipam.addressStatus.${a.status}`),
        text: (a) => t(`ipam.addressStatus.${a.status}`),
      },
      {
        key: 'description',
        header: t('ipam.description'),
        width: 'minmax(160px, 2fr)',
        cell: (a) => a.description ?? '—',
        text: (a) => a.description,
      },
      {
        key: 'source',
        header: t('ipam.source'),
        width: 'minmax(130px, 1fr)',
        cell: (a) => <RecordSourceTag source={a.source} when={false} />,
        text: (a) => a.source?.name ?? t('ipam.enteredHere'),
      },
    ],
    [t],
  );
  const list = useListFilter(columns, rows ?? []);

  return (
    <Page layout="list">
      <PageHeader title={t('nav.items.addresses')} />
      {failed ? (
        <EmptyState
          text={t('ipam.addressesFailed')}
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
                <ResultCount
                  text={<Trans i18nKey="ipam.usedCount" count={rows.length} values={{ n: rows.length }} />}
                />
              </FilterCount>
            )}
          </TableToolbar>
          <DataTable
            id="ip-addresses"
            columns={columns}
            rows={list.rows}
            rowKey={(a) => a.id}
            filter={list.table}
            empty={
              rows === null
                ? null
                : filteredEmpty(
                    list,
                    <EmptyState
                      text={t('ipam.noAddressesAtAll')}
                      action={<Link to="/ipam/prefixes">{t('nav.items.prefixes')}</Link>}
                    />,
                    t,
                  )
            }
          />
        </>
      )}
    </Page>
  );
}
