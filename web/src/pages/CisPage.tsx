// SPDX-License-Identifier: AGPL-3.0-only
// The lists of configuration items (ADR-023): one screen per kind (Network devices, Servers,
// Circuits…), each with the columns that kind has, and "All items" — every kind — where the top
// bar's search lands (`/cis?q=`). The word "configuration item" stays out of the screens.
//
// The whole list is read into the browser (every page of it) so the search box and the column
// funnels narrow all of it, not the first page (ADR-023).

import { useCallback, useEffect, useMemo, useState } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { Link, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { DataTable, type Column } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { FilterChips, FilterCount, FilterSearch } from '../components/ui/ListFilter';
import { filteredEmpty, useListFilter } from '../lib/listFilter';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { ResultCount, TableSpacer, TableToolbar } from '../components/ui/TableToolbar';
import { pickName, useNameMode } from '../lib/nameMode';
import { creatableKinds } from '../lib/ciForm';
import { subtree } from '../components/ui/treeRows';
import {
  getCiVocabulary,
  listAllCis,
  listPlaces,
  type Ci,
  type CiQuery,
  type CiVocabulary,
} from '../services/api';
import { NewCiModal } from './NewCiModal';
import './CisPage.css';
import { useCan } from '../components/shell/sessionContext';

/** The items of a query. A place's are those in it and in everything below it, as its count is; the
 *  server matches the one place, so the places below are matched here. */
async function readItems(query: CiQuery): Promise<Ci[]> {
  const { place_id: placeId, ...rest } = query;
  if (!placeId) return listAllCis(rest);
  const [places, all] = await Promise.all([listPlaces(), listAllCis(rest)]);
  const under = subtree(places, placeId);
  return all.filter((c) => c.place_id !== null && under.has(c.place_id));
}

type Load = { state: 'loading' } | { state: 'failed' } | { state: 'ready' };

/** Which columns each kind's list shows, beyond the name: only what that kind has (a VM has no
 *  model, a certificate no site). `null` is "All items", which shows the kind as well. */
type ColKey =
  | 'kind'
  | 'model'
  | 'os'
  | 'protection'
  | 'policies'
  | 'site'
  | 'owner'
  | 'lifecycle'
  | 'review'
  | 'updated';
const KIND_COLUMNS: Record<string, ColKey[]> = {
  network_device: ['site', 'model', 'os', 'owner', 'lifecycle', 'review', 'updated'],
  device_stack: ['site', 'model', 'owner', 'lifecycle', 'review', 'updated'],
  server: ['site', 'model', 'os', 'owner', 'lifecycle', 'review', 'updated'],
  vm: ['os', 'site', 'owner', 'lifecycle', 'review', 'updated'],
  pc: ['model', 'os', 'owner', 'review', 'updated'],
  circuit: ['site', 'owner', 'lifecycle', 'updated'],
  certificate: ['owner', 'lifecycle', 'updated'],
  domain: ['owner', 'lifecycle', 'updated'],
  hostname: ['protection', 'policies', 'owner', 'updated'],
};
const ALL_COLUMNS: ColKey[] = ['kind', 'model', 'os', 'site', 'owner', 'lifecycle', 'review', 'updated'];

/** One kind's list, or with no `kind`, every kind ("All items", the top bar's search). */
export function CisPage({ kind }: { kind?: string }) {
  const { t, i18n } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const mode = useNameMode();
  const [params] = useSearchParams();
  // "All items" takes what links send it: the top bar's search (`q`, by name), a site's or a
  // team's items (`place_id`, `owner_team_id`). A kind's list reads all of its kind.
  const q = kind ? '' : (params.get('q') ?? '');
  const placeId = kind ? '' : (params.get('place_id') ?? '');
  const teamId = kind ? '' : (params.get('owner_team_id') ?? '');
  const scoped = !!(q || placeId || teamId);

  const [vocab, setVocab] = useState<CiVocabulary | null>(null);
  const [rows, setRows] = useState<Ci[]>([]);
  const [load, setLoad] = useState<Load>({ state: 'loading' });
  const [adding, setAdding] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const retry = useCallback(() => setAttempt((a) => a + 1), []);

  useEffect(() => {
    let live = true;
    getCiVocabulary()
      .then((v) => {
        if (live) setVocab(v);
      })
      .catch(() => {
        if (live) setLoad({ state: 'failed' });
      });
    return () => {
      live = false;
    };
  }, [attempt]);

  useEffect(() => {
    let live = true;
    setLoad({ state: 'loading' });
    readItems({ kind, q: q || undefined, place_id: placeId || undefined, owner_team_id: teamId || undefined })
      .then((all) => {
        if (!live) return;
        setRows(all);
        setLoad({ state: 'ready' });
      })
      .catch(() => {
        if (live) setLoad({ state: 'failed' });
      });
    return () => {
      live = false;
    };
  }, [kind, q, placeId, teamId, attempt]);

  const when = useMemo(
    () => new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' }),
    [i18n.language],
  );
  const columns = useMemo<Column<Ci>[]>(() => {
    const none = <span className="muted">—</span>;
    const site = (c: Ci) => pickName(c.place_name, c.place_name_local, mode);
    const model = (c: Ci) => [c.observed_vendor, c.observed_model].filter(Boolean).join(' ');
    const os = (c: Ci) => [c.observed_os, c.observed_os_version].filter(Boolean).join(' ');
    const protection = (c: Ci) => (c.observed_protection ? t(`protections.${c.observed_protection}`) : '');
    const policies = (c: Ci) => (c.observed_policies ?? []).join(', ');
    const all: Record<ColKey, Column<Ci>> = {
      kind: {
        key: 'kind',
        header: t('cis.columns.kind'),
        width: 'minmax(130px, 2fr)',
        cell: (c) => t(`kinds.${c.kind}`),
        text: (c) => t(`kinds.${c.kind}`),
      },
      model: {
        key: 'model',
        header: <Observed label={t('observed.model')} />,
        label: t('observed.model'),
        width: 'minmax(120px, 2fr)',
        cell: (c) => (c.observed_model ? <span title={model(c)}>{c.observed_model}</span> : none),
        text: model,
      },
      os: {
        key: 'os',
        header: <Observed label={t('observed.os')} />,
        label: t('observed.os'),
        width: 'minmax(110px, 1.5fr)',
        cell: (c) => os(c) || none,
        text: os,
      },
      protection: {
        key: 'protection',
        header: <Observed label={t('observed.protection')} />,
        label: t('observed.protection'),
        width: 'minmax(130px, 1.5fr)',
        cell: (c) =>
          c.observed_protection ? (
            <span className={c.observed_protection === 'protected' ? 'muted' : undefined}>{protection(c)}</span>
          ) : (
            none
          ),
        text: protection,
      },
      policies: {
        key: 'policies',
        header: <Observed label={t('observed.policies')} />,
        label: t('observed.policies'),
        width: 'minmax(120px, 2fr)',
        cell: (c) => policies(c) || none,
        text: policies,
      },
      site: {
        key: 'site',
        header: t('cis.columns.site'),
        width: 'minmax(120px, 2fr)',
        cell: (c) => site(c) ?? none,
        text: site,
      },
      owner: {
        key: 'owner',
        header: t('cis.columns.owner'),
        width: 'minmax(120px, 2fr)',
        cell: (c) => c.owner_team_name ?? none,
        text: (c) => c.owner_team_name,
      },
      lifecycle: {
        key: 'lifecycle',
        header: t('cis.columns.lifecycle'),
        width: 'minmax(90px, 1fr)',
        cell: (c) => t(`lifecycles.${c.lifecycle}`),
        text: (c) => t(`lifecycles.${c.lifecycle}`),
      },
      review: {
        key: 'review',
        header: t('cis.columns.review'),
        width: 'minmax(100px, 1fr)',
        cell: (c) => <span className={c.review === 'confirmed' ? 'muted' : undefined}>{t(`review.${c.review}`)}</span>,
        text: (c) => t(`review.${c.review}`),
      },
      updated: {
        key: 'updated',
        header: t('cis.columns.updated'),
        width: 'minmax(150px, 1fr)',
        cell: (c) => <span className="muted">{when.format(new Date(c.updated_at))}</span>,
        text: (c) => when.format(new Date(c.updated_at)),
        sortValue: (c) => c.updated_at,
      },
    };
    const name: Column<Ci> = {
      key: 'name',
      header: t('cis.columns.name'),
      width: 'minmax(180px, 3fr)',
      cell: (c) => (
        <Link className="dt-link" to={`/cis/${c.id}`}>
          {c.name}
        </Link>
      ),
      text: (c) => c.name,
    };
    const keys = kind ? (KIND_COLUMNS[kind] ?? ALL_COLUMNS) : ALL_COLUMNS;
    return [name, ...keys.map((k) => all[k])];
  }, [t, kind, mode, when]);

  const list = useListFilter(columns, rows);

  const creatable = vocab ? creatableKinds(vocab) : [];
  const canAdd = kind ? creatable.includes(kind) : creatable.length > 0;
  const addButton = (
    <Button type="button" variant="primary" onClick={() => setAdding(true)} disabled={!canAdd}>
      {t('actions.add')}
    </Button>
  );
  const title = kind ? t(`kindLists.${kind}`) : t('cis.allItems');

  return (
    <Page layout="list">
      <PageHeader title={title} actions={canEdit && canAdd ? addButton : undefined} />
      <TableToolbar>
        <FilterSearch list={list} />
        <FilterChips list={list} />
        {scoped && (
          <span className="table-count">
            {q ? <Trans i18nKey="cis.searchedFor" values={{ q }} components={{ b: <strong /> }} /> : t('cis.scoped')}{' '}
            <Link to="/cis">{t('cis.showAll')}</Link>
          </span>
        )}
        <TableSpacer />
        {load.state === 'ready' && (
          <FilterCount list={list}>
            <ResultCount
              text={<Trans i18nKey="cis.count" count={rows.length} components={{ b: <strong /> }} />}
            />
          </FilterCount>
        )}
      </TableToolbar>
      {load.state === 'failed' ? (
        <EmptyState
          text={t('cis.failed')}
          action={
            <Button type="button" onClick={retry}>
              {t('actions.retry')}
            </Button>
          }
        />
      ) : (
        <DataTable
          id={kind ? `cis-${kind}` : 'cis'}
          columns={columns}
          rows={list.rows}
          rowKey={(c) => c.id}
          filter={list.table}
          empty={
            load.state === 'loading'
              ? null
              : filteredEmpty(
                  list,
                  <EmptyState
                    text={kind ? t(`kindLists.empty.${kind}`) : q ? t('cis.noneNamed', { q }) : t('cis.empty')}
                    action={canEdit && canAdd ? addButton : kind ? <Link to="/sources">{t('nav.items.sources')}</Link> : undefined}
                  />,
                  t,
                )
          }
        />
      )}
      {adding && vocab && (
        <NewCiModal
          vocab={vocab}
          initialKind={kind}
          onClose={() => setAdding(false)}
          onCreated={() => {
            setAdding(false);
            retry();
          }}
        />
      )}
    </Page>
  );
}

/** A column of observed values: its header carries the observed mark (ADR-010), in words for a
 *  screen reader. */
function Observed({ label }: { label: string }) {
  const { t } = useTranslation();
  return (
    <>
      {label}{' '}
      <span className="observed-mark" role="img" aria-label={t('ci.observedMark')} title={t('ci.observedMark')}>
        ◉
      </span>
    </>
  );
}
