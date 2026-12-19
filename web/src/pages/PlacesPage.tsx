// SPDX-License-Identifier: AGPL-3.0-only
// Places: the tree on the left, the selected place on the right with what sits there, the other
// names it goes by, and its racks. The selection is in the URL (`?id=`).

import { useEffect, useMemo, useState } from 'react';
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
import { SplitPane } from '../components/ui/SplitPane';
import { TreeList } from '../components/ui/TreeList';
import { subtree } from '../components/ui/treeRows';
import { saveError } from '../lib/ciForm';
import { placeName } from '../lib/places';
import {
  addAlias,
  addRack,
  listAliases,
  listPlaces,
  listRacks,
  removeAlias,
  type Place,
  type PlaceAlias,
  type Rack,
} from '../services/api';
import { DeletePlaceModal } from './DeletePlaceModal';
import { PlaceModal } from './PlaceModal';
import './TwoPane.css';

export function PlacesPage() {
  const { t, i18n } = useTranslation();
  const [params, setParams] = useSearchParams();
  const [places, setPlaces] = useState<Place[] | null>(null);
  const [racks, setRacks] = useState<Rack[]>([]);
  const [failed, setFailed] = useState(false);
  const [modal, setModal] = useState<'add' | 'edit' | 'delete' | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    Promise.all([listPlaces(), listRacks()])
      .then(([p, r]) => {
        if (!live) return;
        setPlaces(p);
        setRacks(r);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [attempt]);

  const selectedId = params.get('id') ?? places?.[0]?.id ?? null;
  const selected = places?.find((p) => p.id === selectedId) ?? null;
  const select = (id: string) => setParams({ id }, { replace: true });
  const reload = () => setAttempt((a) => a + 1);

  const addButton = (
    <Button type="button" variant="primary" onClick={() => setModal('add')}>
      {t('places.add')}
    </Button>
  );

  let body;
  if (failed) {
    body = (
      <EmptyState
        text={t('places.failed')}
        action={
          <Button type="button" onClick={reload}>
            {t('actions.retry')}
          </Button>
        }
      />
    );
  } else if (places && places.length === 0) {
    body = <EmptyState text={t('places.empty')} action={addButton} />;
  } else if (places) {
    body = (
      <SplitPane
        storageKey="census.sites.treeWidth"
        handleLabel={t('split.resize')}
        left={
          <Card title={t('places.tree')}>
          <TreeList
            label={t('places.tree')}
            storageKey="census.sites.treeClosed"
            nodes={places}
            selected={selectedId}
            onSelect={select}
            render={(p) => (
              <>
                <span className="muted">{t(`levels.${p.level}`)}</span>
                {p.site_code && <span className="muted mono">{p.site_code}</span>}
                <span className="two-pane-grow" title={placeName(p, i18n.language)}>
                  {placeName(p, i18n.language)}
                </span>
                {p.ci_count > 0 && <span className="muted">{p.ci_count}</span>}
              </>
            )}
          />
          </Card>
        }
        right={
          selected && (
          <PlaceDetail
            key={selected.id}
            place={selected}
            places={places}
            racks={racks}
            onEdit={() => setModal('edit')}
            onDelete={() => setModal('delete')}
            onChanged={reload}
          />
          )
        }
      />
    );
  }

  return (
    <Page layout="sections">
      <PageHeader title={t('nav.places')} actions={places && places.length > 0 && addButton} />
      {body}
      {modal === 'delete' && selected && (
        <DeletePlaceModal
          place={selected}
          name={placeName(selected, i18n.language)}
          onClose={() => setModal(null)}
          onDeleted={() => {
            setModal(null);
            // Land on what held it, or on the first place left.
            setParams(selected.parent_id ? { id: selected.parent_id } : {}, { replace: true });
            reload();
          }}
        />
      )}
      {(modal === 'add' || modal === 'edit') && places && (
        <PlaceModal
          places={places}
          place={modal === 'edit' ? (selected ?? undefined) : undefined}
          parentId={modal === 'add' ? selectedId : undefined}
          onClose={() => setModal(null)}
          onSaved={(p) => {
            setModal(null);
            select(p.id);
            reload();
          }}
        />
      )}
    </Page>
  );
}

function PlaceDetail({
  place,
  places,
  racks,
  onEdit,
  onDelete,
  onChanged,
}: {
  place: Place;
  places: Place[];
  racks: Rack[];
  onEdit: () => void;
  onDelete: () => void;
  onChanged: () => void;
}) {
  const { t, i18n } = useTranslation();
  const lang = i18n.language;
  const parent = places.find((p) => p.id === place.parent_id);
  const under = useMemo(() => subtree(places, place.id), [places, place.id]);
  const names = new Map(places.map((p) => [p.id, placeName(p, lang)]));
  const here = racks.filter((r) => under.has(r.place_id));
  const ciCount = places.filter((p) => under.has(p.id)).reduce((n, p) => n + p.ci_count, 0);

  return (
    <div className="two-pane-detail">
      <Card
        title={placeName(place, lang)}
        actions={
          <>
            <Button type="button" variant="ghost" onClick={onEdit}>
              {t('actions.edit')}
            </Button>
            <Button type="button" variant="ghost" onClick={onDelete}>
              {t('actions.delete')}
            </Button>
          </>
        }
      >
        <Facts
          items={[
            { key: 'level', label: t('places.level'), value: t(`levels.${place.level}`) },
            { key: 'parent', label: t('places.parent'), value: parent ? placeName(parent, lang) : '—' },
            ...(place.code ? [{ key: 'code', label: t('places.code'), value: <span className="mono">{place.code}</span> }] : []),
            ...(place.level === 'site'
              ? [
                  {
                    key: 'site_code',
                    label: t('places.siteCode'),
                    value: place.site_code ? <span className="mono">{place.site_code}</span> : '—',
                  },
                ]
              : []),
            {
              key: 'cis',
              label: t('nav.cis'),
              value: <Link to={`/cis?place_id=${place.id}`}>{t('places.ciCount', { count: ciCount })}</Link>,
            },
          ]}
        />
      </Card>
      <Aliases place={place} />
      <Card title={t('places.racks')}>
        <AddByName
          label={t('places.rackName')}
          button={t('places.addRack')}
          onAdd={async (name) => {
            await addRack(place.id, name);
            onChanged();
          }}
        />
        <DataTable
          id="racks"
          rows={here}
          rowKey={(r) => r.id}
          columns={[
            { key: 'name', header: t('cis.columns.name'), width: 'minmax(140px, 1fr)', cell: (r) => r.name },
            {
              key: 'where',
              header: t('places.room'),
              width: 'minmax(160px, 2fr)',
              cell: (r) => names.get(r.place_id) ?? '—',
            },
          ]}
          empty={<EmptyState text={t('places.noRacks')} />}
        />
      </Card>
    </div>
  );
}

function Aliases({ place }: { place: Place }) {
  const { t } = useTranslation();
  const [aliases, setAliases] = useState<PlaceAlias[]>([]);
  const [error, setError] = useState<string | null>(null);
  const load = () => {
    listAliases(place.id)
      .then(setAliases)
      .catch(() => setError(t('errors.unreachable')));
  };
  useEffect(load, [place.id]); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <Card title={t('places.aliases')}>
      <AddByName
        label={t('places.alias')}
        button={t('places.addAlias')}
        onAdd={async (alias) => {
          await addAlias(place.id, alias);
          load();
        }}
      />
      {aliases.length > 0 && (
        <ChipRow>
          {aliases.map((a) => (
            <Chip key={a.id}>
              {a.alias}
              <button
                type="button"
                className="chip-remove"
                aria-label={t('places.removeAlias', { alias: a.alias })}
                onClick={() => {
                  setError(null);
                  removeAlias(a.id)
                    .then(load)
                    .catch((e: unknown) => setError(saveError(e, t).message));
                }}
              >
                ✕
              </button>
            </Chip>
          ))}
        </ChipRow>
      )}
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </Card>
  );
}

/** One text box and a button that adds what was typed; the error says why it was refused. */
export function AddByName({
  label,
  button,
  onAdd,
}: {
  label: string;
  button: string;
  onAdd: (name: string) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [value, setValue] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async () => {
    const v = value.trim();
    if (!v || busy) return;
    setBusy(true);
    setError(null);
    try {
      await onAdd(v);
      setValue('');
    } catch (e) {
      setError(saveError(e, t).message);
    }
    setBusy(false);
  };
  return (
    <form
      className="two-pane-add"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <input
        className="field"
        aria-label={label}
        placeholder={label}
        value={value}
        maxLength={200}
        aria-invalid={error ? true : undefined}
        onChange={(e) => setValue(e.target.value)}
      />
      <Button type="submit" disabled={!value.trim() || busy}>
        {button}
      </Button>
      {error && (
        <p className="field-error two-pane-add-error" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}
