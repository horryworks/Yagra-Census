// SPDX-License-Identifier: AGPL-3.0-only
// Configuration items: the ledger's list. Narrowed by kind, part of the name, site and owner team
// (all kept in the URL, so the top bar's search and the overview's links land here), read a page
// at a time, with "+ Add".

import { useCallback, useEffect, useMemo, useState } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { Link, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { DataTable, type Column } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { ResultCount, TableSpacer, TableToolbar } from '../components/ui/TableToolbar';
import { treeRows } from '../components/ui/treeRows';
import { pickName, useNameMode } from '../lib/nameMode';
import { placeName } from '../lib/places';
import { creatableKinds } from '../lib/ciForm';
import {
  getCiVocabulary,
  listCis,
  listPlaces,
  listTeams,
  type Ci,
  type CiQuery,
  type CiVocabulary,
  type Place,
  type Team,
} from '../services/api';
import { NewCiModal } from './NewCiModal';
import './CisPage.css';
import { useCan } from '../components/shell/sessionContext';

const PAGE_SIZE = 100;
const FILTERS = ['kind', 'q', 'place_id', 'owner_team_id'] as const;

type Load = { state: 'loading' } | { state: 'failed' } | { state: 'ready' };

export function CisPage() {
  const { t, i18n } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const mode = useNameMode();
  const [params, setParams] = useSearchParams();
  const query: CiQuery = useMemo(() => {
    const q: CiQuery = { limit: PAGE_SIZE };
    for (const f of FILTERS) {
      const v = params.get(f);
      if (v) q[f] = v;
    }
    return q;
  }, [params]);
  const filtered = FILTERS.some((f) => params.get(f));

  const [vocab, setVocab] = useState<CiVocabulary | null>(null);
  const [places, setPlaces] = useState<Place[]>([]);
  const [teams, setTeams] = useState<Team[]>([]);
  const [rows, setRows] = useState<Ci[]>([]);
  const [nextAfter, setNextAfter] = useState<string | undefined>();
  const [load, setLoad] = useState<Load>({ state: 'loading' });
  const [adding, setAdding] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    Promise.all([getCiVocabulary(), listPlaces(), listTeams()])
      .then(([v, p, tm]) => {
        if (!live) return;
        setVocab(v);
        setPlaces(p);
        setTeams(tm);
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
    listCis(query)
      .then((page) => {
        if (!live) return;
        setRows(page.items);
        setNextAfter(page.next_after);
        setLoad({ state: 'ready' });
      })
      .catch(() => {
        if (live) setLoad({ state: 'failed' });
      });
    return () => {
      live = false;
    };
  }, [query, attempt]);

  const loadMore = useCallback(async () => {
    if (!nextAfter) return;
    try {
      const page = await listCis({ ...query, after: nextAfter });
      setRows((r) => [...r, ...page.items]);
      setNextAfter(page.next_after);
    } catch {
      setLoad({ state: 'failed' });
    }
  }, [query, nextAfter]);

  const setFilter = (key: (typeof FILTERS)[number], value: string) => {
    const next = new URLSearchParams(params);
    if (value) next.set(key, value);
    else next.delete(key);
    setParams(next, { replace: true });
  };

  const canAdd = vocab !== null && creatableKinds(vocab).length > 0;
  const addButton = (
    <Button type="button" variant="primary" onClick={() => setAdding(true)} disabled={!canAdd}>
      {t('actions.add')}
    </Button>
  );

  const when = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' });
  const none = <span className="muted">—</span>;
  const columns: Column<Ci>[] = [
    {
      key: 'name',
      header: t('cis.columns.name'),
      width: 'minmax(180px, 3fr)',
      cell: (c) => (
        <Link className="dt-link" to={`/cis/${c.id}`}>
          {c.name}
        </Link>
      ),
    },
    {
      key: 'kind',
      header: t('cis.columns.kind'),
      width: 'minmax(130px, 2fr)',
      cell: (c) => t(`kinds.${c.kind}`),
    },
    {
      key: 'model',
      header: <Observed label={t('observed.model')} />,
      width: 'minmax(120px, 2fr)',
      cell: (c) =>
        c.observed_model ? (
          <span title={[c.observed_vendor, c.observed_model].filter(Boolean).join(' ')}>{c.observed_model}</span>
        ) : (
          none
        ),
    },
    {
      key: 'os',
      header: <Observed label={t('observed.os')} />,
      width: 'minmax(110px, 1.5fr)',
      cell: (c) => [c.observed_os, c.observed_os_version].filter(Boolean).join(' ') || none,
    },
    {
      key: 'site',
      header: t('cis.columns.site'),
      width: 'minmax(120px, 2fr)',
      cell: (c) => pickName(c.place_name, c.place_name_local, mode) ?? none,
    },
    {
      key: 'owner',
      header: t('cis.columns.owner'),
      width: 'minmax(120px, 2fr)',
      cell: (c) => c.owner_team_name ?? none,
    },
    {
      key: 'lifecycle',
      header: t('cis.columns.lifecycle'),
      width: 'minmax(90px, 1fr)',
      cell: (c) => t(`lifecycles.${c.lifecycle}`),
    },
    {
      key: 'review',
      header: t('cis.columns.review'),
      width: 'minmax(100px, 1fr)',
      cell: (c) => (
        <span className={c.review === 'confirmed' ? 'muted' : undefined}>
          {t(`review.${c.review}`)}
        </span>
      ),
    },
    {
      key: 'updated',
      header: t('cis.columns.updated'),
      width: 'minmax(150px, 1fr)',
      cell: (c) => <span className="muted">{when.format(new Date(c.updated_at))}</span>,
    },
  ];

  const kind = params.get('kind') ?? '';
  return (
    <Page layout="list">
      <PageHeader title={t('nav.cis')} actions={canEdit ? addButton : undefined} />
      <div className="cis-kinds" role="group" aria-label={t('cis.columns.kind')}>
        {['', ...(vocab?.kinds.map((k) => k.kind) ?? [])].map((k) => (
          <button
            key={k || 'all'}
            type="button"
            className="cis-kind"
            aria-pressed={kind === k}
            onClick={() => setFilter('kind', k)}
          >
            {k ? t(`kinds.${k}`) : t('cis.allKinds')}
          </button>
        ))}
      </div>
      <TableToolbar>
        <input
          className="field cis-search"
          type="search"
          aria-label={t('shell.search')}
          placeholder={t('cis.searchName')}
          defaultValue={params.get('q') ?? ''}
          key={params.get('q') ?? ''}
          onKeyDown={(e) => {
            if (e.key === 'Enter') setFilter('q', e.currentTarget.value.trim());
          }}
        />
        <label className="cis-filter">
          {t('cis.columns.site')}
          <select
            className="field"
            value={params.get('place_id') ?? ''}
            onChange={(e) => setFilter('place_id', e.target.value)}
          >
            <option value="">{t('cis.all')}</option>
            {treeRows(places).map(({ node, depth }) => (
              <option key={node.id} value={node.id}>
                {'\u00a0\u00a0'.repeat(depth)}
                {placeName(node, i18n.language, mode)}
              </option>
            ))}
          </select>
        </label>
        <label className="cis-filter">
          {t('cis.columns.owner')}
          <select
            className="field"
            value={params.get('owner_team_id') ?? ''}
            onChange={(e) => setFilter('owner_team_id', e.target.value)}
          >
            <option value="">{t('cis.all')}</option>
            {teams.map((tm) => (
              <option key={tm.id} value={tm.id}>
                {tm.name}
              </option>
            ))}
          </select>
        </label>
        {filtered && (
          <Button type="button" variant="ghost" onClick={() => setParams({}, { replace: true })}>
            {t('cis.clearFilters')}
          </Button>
        )}
        <TableSpacer />
        {load.state === 'ready' && (
          <ResultCount
            text={
              <Trans
                i18nKey={nextAfter ? 'cis.countMore' : 'cis.count'}
                count={rows.length}
                components={{ b: <strong /> }}
              />
            }
          />
        )}
      </TableToolbar>
      {load.state === 'failed' ? (
        <EmptyState
          text={t('cis.failed')}
          action={
            <Button type="button" onClick={() => setAttempt((a) => a + 1)}>
              {t('actions.retry')}
            </Button>
          }
        />
      ) : (
        <DataTable
          id="cis"
          columns={columns}
          rows={rows}
          rowKey={(c) => c.id}
          empty={
            load.state === 'loading' ? null : (
              <EmptyState
                text={filtered ? t('cis.emptyFiltered') : t('cis.empty')}
                action={filtered ? undefined : addButton}
              />
            )
          }
        />
      )}
      {nextAfter && load.state === 'ready' && (
        <div className="table-more">
          <Button type="button" variant="ghost" onClick={() => void loadMore()}>
            {t('actions.loadMore')}
          </Button>
        </div>
      )}
      {adding && vocab && (
        <NewCiModal
          vocab={vocab}
          initialKind={kind || undefined}
          onClose={() => setAdding(false)}
          onCreated={() => {
            setAdding(false);
            setAttempt((a) => a + 1);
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
