// SPDX-License-Identifier: AGPL-3.0-only
// Network (ADR-019): the prefix tree on the left, the selected prefix on the right with the
// addresses it holds. A prefix or address a source still sends is that source's: it carries the
// source's tag and has no Edit or Delete. The selection is in the URL (`?id=`).

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Card } from '../components/ui/Card';
import { FilteredTable } from '../components/ui/FilteredTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Facts } from '../components/ui/Facts';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { SplitPane } from '../components/ui/SplitPane';
import { TreeList } from '../components/ui/TreeList';
import { parseCidr, prefixTree, usage, type PrefixNode } from '../lib/prefixes';
import {
  isOwned,
  listAddressesWithin,
  listPlaces,
  listPrefixes,
  type IpAddress,
  type Place,
  type Prefix,
} from '../services/api';
import { AddressModal, DeleteRecordModal, PrefixModal } from './NetworkModals';
import { RecordSourceTag } from './RecordSource';
import './TwoPane.css';
import './NetworkPage.css';
import { useCan } from '../components/shell/sessionContext';

type Dialog =
  | { kind: 'prefix'; prefix?: Prefix; within?: Prefix }
  | { kind: 'address'; address?: IpAddress; within: Prefix }
  | { kind: 'deletePrefix'; prefix: Prefix }
  | { kind: 'deleteAddress'; address: IpAddress };

export function NetworkPage() {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [params, setParams] = useSearchParams();
  const [prefixes, setPrefixes] = useState<Prefix[] | null>(null);
  const [sites, setSites] = useState<Place[]>([]);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [dialog, setDialog] = useState<Dialog | null>(null);

  useEffect(() => {
    let live = true;
    setFailed(false);
    Promise.all([listPrefixes(), listPlaces()])
      .then(([p, places]) => {
        if (!live) return;
        setPrefixes(p);
        setSites(places.filter((x) => x.level === 'site'));
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [attempt]);

  const nodes = prefixes ? prefixTree(prefixes) : [];
  const first = nodes.find((n) => n.kind === 'prefix');
  const selectedId = params.get('id') ?? first?.id ?? null;
  const selected = prefixes?.find((p) => p.id === selectedId) ?? null;
  const select = (id: string) => {
    // A VRF row groups prefixes; it is not one to show.
    if (!id.startsWith('vrf:')) setParams({ id }, { replace: true });
  };
  const reload = () => setAttempt((a) => a + 1);

  const addButton = canEdit ? (
    <Button type="button" variant="primary" onClick={() => setDialog({ kind: 'prefix' })}>
      {t('ipam.addPrefix')}
    </Button>
  ) : undefined;

  let body;
  if (failed) {
    body = (
      <EmptyState
        text={t('ipam.failed')}
        action={
          <Button type="button" onClick={reload}>
            {t('actions.retry')}
          </Button>
        }
      />
    );
  } else if (prefixes && prefixes.length === 0) {
    body = <EmptyState text={t('ipam.empty')} action={addButton} />;
  } else if (prefixes) {
    body = (
      <SplitPane
        storageKey="census.network.treeWidth"
        handleLabel={t('split.resize')}
        left={
          <Card title={t('ipam.prefixes')} actions={<span className="muted">{prefixes.length}</span>}>
            <TreeList<PrefixNode>
              label={t('ipam.prefixes')}
              storageKey="census.network.treeClosed"
              nodes={nodes}
              selected={selectedId}
              onSelect={select}
              render={(n) => (n.kind === 'vrf' ? <VrfRow vrf={n.vrf} /> : <PrefixRow prefix={n.prefix} />)}
            />
          </Card>
        }
        right={
          selected && (
            <PrefixDetail
              key={selected.id}
              prefix={selected}
              prefixes={prefixes}
              showVrf={prefixes.some((p) => p.vrf !== null)}
              onDialog={setDialog}
              reloadKey={attempt}
            />
          )
        }
      />
    );
  }

  const done = () => {
    setDialog(null);
    reload();
  };

  return (
    <Page layout="sections">
      <PageHeader title={t('nav.items.prefixes')} actions={prefixes && prefixes.length > 0 && addButton} />
      {body}
      {dialog?.kind === 'prefix' && (
        <PrefixModal
          prefix={dialog.prefix}
          within={dialog.within}
          sites={sites}
          onClose={() => setDialog(null)}
          onSaved={(p) => {
            setDialog(null);
            setParams({ id: p.id }, { replace: true });
            reload();
          }}
        />
      )}
      {dialog?.kind === 'address' && (
        <AddressModal address={dialog.address} within={dialog.within} onClose={() => setDialog(null)} onSaved={done} />
      )}
      {dialog?.kind === 'deletePrefix' && (
        <DeleteRecordModal
          what="prefix"
          id={dialog.prefix.id}
          name={dialog.prefix.cidr}
          onClose={() => setDialog(null)}
          onDeleted={() => {
            setDialog(null);
            setParams({}, { replace: true });
            reload();
          }}
        />
      )}
      {dialog?.kind === 'deleteAddress' && (
        <DeleteRecordModal
          what="address"
          id={dialog.address.id}
          name={dialog.address.address}
          onClose={() => setDialog(null)}
          onDeleted={done}
        />
      )}
    </Page>
  );
}

function VrfRow({ vrf }: { vrf: string }) {
  const { t } = useTranslation();
  return (
    <>
      <span className="muted">{t('ipam.vrf')}</span>
      <span className="two-pane-grow mono network-strong">{vrf}</span>
    </>
  );
}

function PrefixRow({ prefix }: { prefix: Prefix }) {
  const { used, of } = usage(prefix);
  const share = of && of > 0n ? Math.min(100, Math.round((used / Number(of)) * 100)) : null;
  return (
    <>
      <span className="mono">{prefix.cidr}</span>
      <span className="two-pane-grow muted" title={prefix.description ?? undefined}>
        {prefix.description}
      </span>
      {isOwned(prefix) && (
        <span className="observed-mark" aria-hidden="true">
          ◉
        </span>
      )}
      {share !== null && (
        <span className="network-bar" aria-hidden="true">
          <span className={share >= 90 ? 'is-full' : share >= 75 ? 'is-high' : ''} style={{ width: `${share}%` }} />
        </span>
      )}
    </>
  );
}

function PrefixDetail({
  prefix,
  prefixes,
  showVrf,
  onDialog,
  reloadKey,
}: {
  prefix: Prefix;
  prefixes: Prefix[];
  showVrf: boolean;
  onDialog: (d: Dialog) => void;
  reloadKey: number;
}) {
  const { t, i18n } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [addresses, setAddresses] = useState<IpAddress[] | null>(null);
  const [failed, setFailed] = useState(false);
  const owned = isOwned(prefix);
  const nodes = prefixTree(prefixes);
  const parentId = nodes.find((n) => n.id === prefix.id)?.parent_id ?? null;
  const parent = prefixes.find((p) => p.id === parentId);
  const { used, of } = usage(prefix);
  const nf = new Intl.NumberFormat(i18n.language);
  const family = parseCidr(prefix.cidr)?.family;

  useEffect(() => {
    let live = true;
    setFailed(false);
    listAddressesWithin(prefix.cidr, prefix.vrf)
      .then((a) => {
        if (live) setAddresses(a);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [prefix.cidr, prefix.vrf, reloadKey]);

  return (
    <div className="two-pane-detail">
      <Card
        title={
          <span className="mono">
            {prefix.cidr} <span className="muted">· {t(`ipam.prefixStatus.${prefix.status}`)}</span>
          </span>
        }
        actions={
          canEdit && (
          <>
            {!owned && (
              <>
                <Button type="button" variant="ghost" onClick={() => onDialog({ kind: 'prefix', prefix })}>
                  {t('actions.edit')}
                </Button>
                <Button type="button" variant="ghost" onClick={() => onDialog({ kind: 'deletePrefix', prefix })}>
                  {t('actions.delete')}
                </Button>
              </>
            )}
            <Button type="button" variant="ghost" onClick={() => onDialog({ kind: 'prefix', within: prefix })}>
              {t('ipam.addChild')}
            </Button>
          </>
          )
        }
      >
        <Facts
          items={[
            { key: 'source', label: t('ipam.source'), value: <RecordSourceTag source={prefix.source} /> },
            {
              key: 'site',
              label: t('ipam.site'),
              value: prefix.site_id ? <Link to={`/sites?id=${prefix.site_id}`}>{prefix.site_name}</Link> : '—',
            },
            ...(showVrf ? [{ key: 'vrf', label: t('ipam.vrf'), value: prefix.vrf ?? '—' }] : []),
            { key: 'description', label: t('ipam.description'), value: prefix.description || '—' },
            { key: 'parent', label: t('ipam.parent'), value: <span className="mono">{parent?.cidr ?? '—'}</span> },
            {
              key: 'used',
              label: t('ipam.used'),
              value:
                of === null
                  ? t('ipam.usedCount', { count: used, n: nf.format(used) })
                  : t('ipam.usedOf', { used: nf.format(used), of: nf.format(of) }),
            },
          ]}
        />
      </Card>
      <Card
        title={t('ipam.addresses')}
        actions={
          canEdit && (
            <Button type="button" variant="ghost" onClick={() => onDialog({ kind: 'address', within: prefix })}>
              {t('ipam.addAddress')}
            </Button>
          )
        }
      >
        {failed ? (
          <EmptyState text={t('ipam.addressesFailed')} />
        ) : (
          <FilteredTable
            id="addresses"
            rows={addresses ?? []}
            rowKey={(a) => a.id}
            columns={[
              {
                key: 'address',
                header: t('ipam.address'),
                width: family === 6 ? 'minmax(220px, 2fr)' : 'minmax(140px, 1fr)',
                cell: (a) => <span className="mono">{`${a.address}/${a.prefix_length}`}</span>,
                text: (a) => `${a.address}/${a.prefix_length}`,
              },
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
                width: 'minmax(120px, 1fr)',
                cell: (a) => (a.ci_id ? <Link to={`/cis/${a.ci_id}`}>{a.ci_name}</Link> : '—'),
                text: (a) => a.ci_name,
              },
              {
                key: 'status',
                header: t('ipam.status'),
                width: 'minmax(90px, 1fr)',
                cell: (a) => t(`ipam.addressStatus.${a.status}`),
              },
              {
                key: 'source',
                header: t('ipam.source'),
                width: 'minmax(110px, 1fr)',
                cell: (a) => <RecordSourceTag source={a.source} when={false} />,
                text: (a) => a.source?.name ?? t('ipam.enteredHere'),
              },
              {
                key: 'actions',
                header: '',
                width: 'minmax(130px, auto)',
                cell: (a) =>
                  canEdit &&
                  !isOwned(a) && (
                    <span className="network-row-actions">
                      <Button
                        type="button"
                        variant="ghost"
                        onClick={() => onDialog({ kind: 'address', address: a, within: prefix })}
                      >
                        {t('actions.edit')}
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        onClick={() => onDialog({ kind: 'deleteAddress', address: a })}
                      >
                        {t('actions.delete')}
                      </Button>
                    </span>
                  ),
              },
            ]}
            empty={<EmptyState text={addresses === null ? t('ipam.loading') : t('ipam.noAddresses')} />}
          />
        )}
      </Card>
    </div>
  );
}
