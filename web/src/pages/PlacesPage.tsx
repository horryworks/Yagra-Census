// SPDX-License-Identifier: AGPL-3.0-only
// Places: the tree on the left, the selected place on the right with what sits there, the other
// names it goes by, and its racks. The selection is in the URL (`?id=`).

import { useEffect, useMemo, useState, type ReactNode } from 'react';
import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import { Link, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Card } from '../components/ui/Card';
import { Chip, ChipRow } from '../components/ui/Chip';
import { FilteredTable } from '../components/ui/FilteredTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Facts, type Fact } from '../components/ui/Facts';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { SplitPane } from '../components/ui/SplitPane';
import { TreeList } from '../components/ui/TreeList';
import { subtree } from '../components/ui/treeRows';
import { saveError } from '../lib/ciForm';
import { setNameMode, useNameMode } from '../lib/nameMode';
import { mapUrl, placeName, zoneLabel } from '../lib/places';
import { Segmented } from '../components/ui/Segmented';
import {
  addAlias,
  addRack,
  isOwned,
  listAliases,
  listPlaces,
  listRacks,
  removeRack,
  removeAlias,
  type Place,
  type PlaceAlias,
  type Rack,
} from '../services/api';
import { DeletePlaceModal } from './DeletePlaceModal';
import { PlaceModal } from './PlaceModal';
import { RecordSourceTag } from './RecordSource';
import './TwoPane.css';
import { useCan } from '../components/shell/sessionContext';

/** The tree's row that holds the sites not placed yet; not a place. */
const UNPLACED = 'unplaced';
type TreeRow = Place | { id: string; parent_id: null; unplaced: number };

export function PlacesPage() {
  const { t, i18n } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const mode = useNameMode();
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

  // A site a source sent that matched none here has no parent until a person files it (ADR-019):
  // the tree shows those under one "Not placed yet" row.
  const unplaced = places?.filter((p) => p.parent_id === null && p.level === 'site') ?? [];
  const nodes: TreeRow[] = places
    ? [
        ...places.map((p) => ({ ...p, parent_id: p.parent_id ?? (p.level === 'site' ? UNPLACED : null) })),
        ...(unplaced.length > 0 ? [{ id: UNPLACED, parent_id: null, unplaced: unplaced.length }] : []),
      ]
    : [];
  const selectedId = params.get('id') ?? places?.[0]?.id ?? null;
  const selected = places?.find((p) => p.id === selectedId) ?? null;
  const select = (id: string) => {
    if (id !== UNPLACED) setParams({ id }, { replace: true });
  };
  const reload = () => setAttempt((a) => a + 1);

  const addButton = canEdit ? (
    <Button type="button" variant="primary" onClick={() => setModal('add')}>
      {t('places.add')}
    </Button>
  ) : undefined;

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
          <Card
            title={t('places.tree')}
            actions={
              <Segmented
                label={t('names.label')}
                value={mode}
                options={[
                  { value: 'en', label: t('names.en') },
                  { value: 'local', label: t('names.local') },
                ]}
                onChange={setNameMode}
              />
            }
          >
          <TreeList<TreeRow>
            label={t('places.tree')}
            storageKey="census.sites.treeClosed"
            nodes={nodes}
            selected={selectedId}
            onSelect={select}
            render={(p) =>
              'unplaced' in p ? (
                <>
                  <span className="two-pane-grow places-unplaced">{t('places.unplaced')}</span>
                  <span className="muted">{p.unplaced}</span>
                </>
              ) : (
              <>
                <span className="muted">{t(`levels.${p.level}`)}</span>
                {p.site_code && <span className="muted mono">{p.site_code}</span>}
                <span className="two-pane-grow" title={placeName(p, i18n.language, mode)}>
                  {placeName(p, i18n.language, mode)}
                </span>
                {isOwned(p) && (
                  <span className="observed-mark" aria-hidden="true">
                    ◉
                  </span>
                )}
                {p.ci_count > 0 && <span className="muted">{p.ci_count}</span>}
              </>
              )
            }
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
          name={placeName(selected, i18n.language, mode)}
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
  const canEdit = useCan('edit_ledger');
  const lang = i18n.language;
  const mode = useNameMode();
  const parent = places.find((p) => p.id === place.parent_id);
  const under = useMemo(() => subtree(places, place.id), [places, place.id]);
  const names = new Map(places.map((p) => [p.id, placeName(p, lang, mode)]));
  const [rackError, setRackError] = useState<string | null>(null);
  const here = racks.filter((r) => under.has(r.place_id));
  const ciCount = places.filter((p) => under.has(p.id)).reduce((n, p) => n + p.ci_count, 0);
  const owned = isOwned(place);
  const facts: Fact[] = [
    { key: 'level', label: t('places.level'), value: t(`levels.${place.level}`) },
    {
      key: 'parent',
      label: t('places.parent'),
      value: parent ? (
        placeName(parent, lang, mode)
      ) : place.level === 'site' ? (
        <span className="places-unplaced">{t('places.unplaced')}</span>
      ) : (
        '—'
      ),
    },
    ...(place.code ? [{ key: 'code', label: t('places.code'), value: <span className="mono">{place.code}</span> }] : []),
    ...detailFacts(place, t, lang),
    {
      key: 'cis',
      label: t('nav.cis'),
      value: <Link to={`/cis?place_id=${place.id}`}>{t('places.ciCount', { count: ciCount })}</Link>,
    },
  ];
  // What a source fills sits on a card of its own, under the source's tag (ADR-010, ADR-019).
  const fromSource = owned ? facts.filter((f) => SOURCE_FIELDS.has(f.key)) : [];
  const recorded = owned ? facts.filter((f) => !SOURCE_FIELDS.has(f.key)) : facts;

  return (
    <div className="two-pane-detail">
      <Card
        title={placeName(place, lang, mode)}
        actions={
          canEdit && (
          <>
            <Button type="button" variant={!parent && place.level === 'site' ? 'primary' : 'ghost'} onClick={onEdit}>
              {!parent && place.level === 'site' ? t('places.placeIt') : t('actions.edit')}
            </Button>
            {!owned && (
              <Button type="button" variant="ghost" onClick={onDelete}>
                {t('actions.delete')}
              </Button>
            )}
          </>
          )
        }
      >
        <Facts items={recorded} />
      </Card>
      {owned && (
        <Card title={<RecordSourceTag source={place.source} />}>
          <Facts items={fromSource} />
        </Card>
      )}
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
        {rackError && (
          <p className="form-error" role="alert">
            {rackError}
          </p>
        )}
        <FilteredTable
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
            {
              key: 'remove',
              header: '',
              width: '110px',
              cell: (r) =>
                canEdit && (
                  <Button
                    type="button"
                    variant="ghost"
                    onClick={() => {
                      setRackError(null);
                      removeRack(r.id)
                        .then(onChanged)
                        .catch((e: unknown) => setRackError(saveError(e, t).message));
                    }}
                  >
                    {t('actions.remove')}
                  </Button>
                ),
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
  const canEdit = useCan('edit_ledger');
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
              {canEdit && (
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
              )}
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
  const canEdit = useCan('edit_ledger');
  const [value, setValue] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!canEdit) return null;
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

/** The facts a source fills when one fills the site (ADR-019). */
const SOURCE_FIELDS = new Set(['name', 'status', 'time_zone', 'address', 'position']);

/** The facts a person adds beyond the name (ADR-014, ADR-015), for the levels that carry them. */
function detailFacts(place: Place, t: TFunction, lang: string): Fact[] {
  const or = (v: ReactNode) => v || '—';
  const named = ['site', 'building', 'room'].includes(place.level);
  const out: Fact[] = [];
  if (place.level === 'site') {
    out.push({ key: 'site_code', label: t('places.siteCode'), value: or(place.site_code && <span className="mono">{place.site_code}</span>) });
  }
  if (named) {
    out.push({ key: 'name', label: t('places.nameEn'), value: place.name });
    out.push({ key: 'name_local', label: t('places.nameLocal'), value: or(place.name_local) });
  }
  if (place.level !== 'site') return out;
  out.push(
    { key: 'status', label: t('places.status'), value: t(`places.statuses.${place.status}`) },
    { key: 'time_zone', label: t('places.timeZone'), value: or(place.time_zone && `${zoneLabel(place.time_zone)} · ${localTime(place.time_zone, lang)}`) },
    { key: 'postal_code', label: t('places.postalCode'), value: or(place.postal_code && <span className="mono">{place.postal_code}</span>) },
    { key: 'address', label: t('places.address'), value: or(place.address && <span className="pre-line">{place.address}</span>) },
    { key: 'address_local', label: t('places.addressLocal'), value: or(place.address_local && <span className="pre-line">{place.address_local}</span>) },
    // Last of the site's facts, so it sits just above the configuration items.
    {
      key: 'position',
      label: t('places.position'),
      value: or(
        place.latitude !== null &&
          place.longitude !== null && (
            <a className="mono" href={mapUrl(place.latitude, place.longitude)} target="_blank" rel="noopener noreferrer">
              {`${place.latitude}, ${place.longitude}`}
            </a>
          ),
      ),
    },
  );
  return out;
}

/** The time now at the site, so the zone reads as something a person can use. */
function localTime(zone: string, lang: string): string {
  try {
    return new Intl.DateTimeFormat(lang, { timeZone: zone, hour: '2-digit', minute: '2-digit' }).format(new Date());
  } catch {
    return '';
  }
}
