// SPDX-License-Identifier: AGPL-3.0-only
// Configuration items: the ledger's list, narrowed by kind, read a page at a time, with "+ Add".

import { useCallback, useEffect, useState } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { DataTable, type Column } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { ResultCount, TableSpacer, TableToolbar } from '../components/ui/TableToolbar';
import { creatableKinds } from '../lib/ciForm';
import { getCiVocabulary, listCis, type Ci, type CiVocabulary } from '../services/api';
import { NewCiModal } from './NewCiModal';

const PAGE_SIZE = 100;

type Load = { state: 'loading' } | { state: 'failed' } | { state: 'ready' };

export function CisPage() {
  const { t, i18n } = useTranslation();
  const [vocab, setVocab] = useState<CiVocabulary | null>(null);
  const [kind, setKind] = useState('');
  const [rows, setRows] = useState<Ci[]>([]);
  const [nextAfter, setNextAfter] = useState<string | undefined>();
  const [load, setLoad] = useState<Load>({ state: 'loading' });
  const [adding, setAdding] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setLoad({ state: 'loading' });
    Promise.all([getCiVocabulary(), listCis({ kind: kind || undefined, limit: PAGE_SIZE })])
      .then(([v, page]) => {
        if (!live) return;
        setVocab(v);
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
  }, [kind, attempt]);

  const loadMore = useCallback(async () => {
    if (!nextAfter) return;
    try {
      const page = await listCis({ kind: kind || undefined, after: nextAfter, limit: PAGE_SIZE });
      setRows((r) => [...r, ...page.items]);
      setNextAfter(page.next_after);
    } catch {
      setLoad({ state: 'failed' });
    }
  }, [kind, nextAfter]);

  const canAdd = vocab !== null && creatableKinds(vocab).length > 0;
  const addButton = (
    <Button type="button" variant="primary" onClick={() => setAdding(true)} disabled={!canAdd}>
      {t('actions.add')}
    </Button>
  );

  const when = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' });
  const columns: Column<Ci>[] = [
    {
      key: 'name',
      header: t('cis.columns.name'),
      width: 'minmax(200px, 3fr)',
      cell: (c) => (
        <Link className="dt-link" to={`/cis/${c.id}`}>
          {c.name}
        </Link>
      ),
    },
    { key: 'kind', header: t('cis.columns.kind'), width: 'minmax(140px, 2fr)', cell: (c) => t(`kinds.${c.kind}`) },
    {
      key: 'lifecycle',
      header: t('cis.columns.lifecycle'),
      width: 'minmax(100px, 1fr)',
      cell: (c) => t(`lifecycles.${c.lifecycle}`),
    },
    {
      key: 'review',
      header: t('cis.columns.review'),
      width: 'minmax(100px, 1fr)',
      cell: (c) => <span className={c.review === 'confirmed' ? 'muted' : undefined}>{t(`review.${c.review}`)}</span>,
    },
    {
      key: 'updated',
      header: t('cis.columns.updated'),
      width: 'minmax(160px, 1fr)',
      cell: (c) => <span className="muted">{when.format(new Date(c.updated_at))}</span>,
    },
  ];

  return (
    <Page layout="list">
      <PageHeader title={t('nav.cis')} />
      <TableToolbar>
        <select
          className="field"
          aria-label={t('cis.columns.kind')}
          value={kind}
          onChange={(e) => setKind(e.target.value)}
        >
          <option value="">{t('cis.allKinds')}</option>
          {vocab?.kinds.map((k) => (
            <option key={k.kind} value={k.kind}>
              {t(`kinds.${k.kind}`)}
            </option>
          ))}
        </select>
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
        {addButton}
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
              <EmptyState text={kind ? t('cis.emptyKind') : t('cis.empty')} action={kind ? undefined : addButton} />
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
