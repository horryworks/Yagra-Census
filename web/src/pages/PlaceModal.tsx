// SPDX-License-Identifier: AGPL-3.0-only
// Add a place to the Sites tree, or rename / move one. A country or state is chosen from the
// bundled ISO 3166 list rather than typed (ADR-013); a state's list is its parent country's.
// Which level may sit under which is the server's rule; a refused parent comes back as an error
// on that field.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { subtree, treeRows } from '../components/ui/treeRows';
import { saveError } from '../lib/ciForm';
import { useNameMode } from '../lib/nameMode';
import { choosable, countryOf, geoName, placeName, zoneLabel, zonesFor } from '../lib/places';
import { RecordSourceTag } from './RecordSource';
import {
  ApiError,
  PLACE_STATUSES,
  isOwned,
  createPlace,
  listCountries,
  listStates,
  listTimeZones,
  updatePlace,
  type GeoEntry,
  type Place,
  type PlaceDetails,
  type PlaceStatus,
  type TimeZone,
} from '../services/api';

/** The levels a person enters, top down. Cloud regions and zones come from observations. */
const ENTERED_LEVELS = ['region', 'country', 'state', 'site', 'building', 'room'] as const;
const CODED = new Set(['country', 'state']);
/** The levels named by a person that also carry a local name (ADR-015). */
const LOCAL_NAMED = new Set(['site', 'building', 'room']);

/** The detail fields as the form holds them: text, as typed. */
type DetailText = Record<'name_local' | 'time_zone' | 'latitude' | 'longitude' | 'postal_code' | 'address' | 'address_local', string>;

function detailText(p: Place | undefined): DetailText {
  const s = (v: string | number | null | undefined) => (v == null ? '' : String(v));
  return {
    name_local: s(p?.name_local),
    time_zone: s(p?.time_zone),
    latitude: s(p?.latitude),
    longitude: s(p?.longitude),
    postal_code: s(p?.postal_code),
    address: s(p?.address),
    address_local: s(p?.address_local),
  };
}

/** What to send for the fields this level carries; a coordinate that is not a number is named. */
function detailBody(d: DetailText, site: boolean, named: boolean): PlaceDetails | { bad: 'latitude' | 'longitude' } {
  const text = (v: string) => v.trim() || null;
  const num = (v: string) => (v.trim() === '' ? null : Number(v));
  const out: PlaceDetails = {};
  if (named) out.name_local = text(d.name_local);
  if (site) {
    const latitude = num(d.latitude);
    const longitude = num(d.longitude);
    if (latitude !== null && !Number.isFinite(latitude)) return { bad: 'latitude' };
    if (longitude !== null && !Number.isFinite(longitude)) return { bad: 'longitude' };
    Object.assign(out, {
      time_zone: text(d.time_zone),
      latitude,
      longitude,
      postal_code: text(d.postal_code),
      address: text(d.address),
      address_local: text(d.address_local),
    });
  }
  return out;
}

export function PlaceModal({
  places,
  place,
  parentId,
  onClose,
  onSaved,
}: {
  places: Place[];
  /** Present when editing; absent when adding. */
  place?: Place;
  /** Where a new place goes, preset from the selection. */
  parentId?: string | null;
  onClose: () => void;
  onSaved: (p: Place) => void;
}) {
  const { t, i18n } = useTranslation();
  const lang = i18n.language;
  const mode = useNameMode();
  const preset = places.find((p) => p.id === parentId);
  const [level, setLevel] = useState<string>(place?.level ?? nextLevel(preset?.level));
  const [name, setName] = useState(place?.name ?? '');
  const [code, setCode] = useState('');
  const [siteCode, setSiteCode] = useState(place?.site_code ?? '');
  const [siteCodeError, setSiteCodeError] = useState<string | null>(null);
  const [parent, setParent] = useState(place?.parent_id ?? parentId ?? '');
  const [status, setStatus] = useState<PlaceStatus>(place?.status ?? 'active');
  // What a source fills is shown but not a person's to change (ADR-019).
  const owned = place ? isOwned(place) : false;
  const bySource = owned && place ? <RecordSourceTag source={place.source} when={false} /> : undefined;
  const [details, setDetails] = useState<DetailText>(() => detailText(place));
  const [detailErrors, setDetailErrors] = useState<Partial<Record<keyof DetailText, string>>>({});
  const [zones, setZones] = useState<TimeZone[]>([]);
  const [list, setList] = useState<GeoEntry[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [parentError, setParentError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  // A place cannot move under itself or anything under it.
  const blocked = place ? subtree(places, place.id) : new Set<string>();
  const coded = !place && CODED.has(level);
  const isSite = (place?.level ?? level) === 'site';
  const isNamed = LOCAL_NAMED.has(place?.level ?? level);
  const { near, rest } = zonesFor(zones, countryOf(places, parent || null));
  const setDetail = (k: keyof DetailText) => (e: { target: { value: string } }) =>
    setDetails((d) => ({ ...d, [k]: e.target.value }));
  // A state's list is its parent country's.
  const parentCountry = places.find((p) => p.id === parent && p.level === 'country')?.code ?? null;

  useEffect(() => {
    let live = true;
    setList(null);
    setCode('');
    const load =
      level === 'country' ? listCountries() : level === 'state' && parentCountry ? listStates(parentCountry) : null;
    load
      ?.then((l) => {
        if (live) setList(l);
      })
      .catch(() => {
        if (live) setFormError(t('errors.unreachable'));
      });
    return () => {
      live = false;
    };
  }, [level, parentCountry, t]);

  // The zones are a site's only; read them once one is in the form.
  useEffect(() => {
    if (!isSite || zones.length > 0) return;
    let live = true;
    listTimeZones()
      .then((z) => {
        if (live) setZones(z);
      })
      .catch(() => {
        if (live) setFormError(t('errors.unreachable'));
      });
    return () => {
      live = false;
    };
  }, [isSite, zones.length, t]);

  const ready = coded ? code !== '' : name.trim() !== '';

  const submit = async () => {
    setBusy(true);
    setNameError(null);
    setParentError(null);
    setSiteCodeError(null);
    setDetailErrors({});
    setFormError(null);
    const body = detailBody(details, isSite, isNamed);
    if ('bad' in body) {
      setDetailErrors({ [body.bad]: t('places.notANumber') });
      setBusy(false);
      return;
    }
    try {
      const saved = place
        ? await updatePlace(place.id, {
            ...(CODED.has(place.level) ? {} : { name: name.trim() }),
            ...(isSite ? { site_code: siteCode.trim() || null, status } : {}),
            ...body,
            parent_id: parent || null,
          })
        : await createPlace({
            level,
            ...(coded ? { code } : { name: name.trim() }),
            ...(isSite && siteCode.trim() ? { site_code: siteCode.trim() } : {}),
            ...(isSite ? { status } : {}),
            ...body,
            parent_id: parent || null,
          });
      onSaved(saved);
    } catch (e) {
      const err = saveError(e, t);
      if (e instanceof ApiError && e.field === 'site_code') {
        setSiteCodeError(t(e.code === 'duplicate' ? 'places.siteCodeTaken' : 'places.siteCodeFormat'));
      } else if (e instanceof ApiError && e.field && e.field in details) {
        const k = e.field as keyof DetailText;
        // A missing coordinate is "required"; anything else is the value's shape.
        setDetailErrors({ [k]: t(e.code === 'required' ? 'places.bothCoordinates' : `places.bad.${k}`) });
      } else if (err.field === 'name') setNameError(err.message);
      else if (e instanceof ApiError && e.field === 'parent_id') setParentError(t('places.badParent'));
      else setFormError(err.message);
      setBusy(false);
    }
  };

  return (
    <Modal
      title={place ? t('places.edit') : t('places.new')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={ready}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={place ? t('actions.save') : t('actions.register')}
        />
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (ready && !busy) void submit();
        }}
      >
        <Fields>
          {!place && (
            <Field label={t('places.level')}>
              <select className="field" value={level} onChange={(e) => setLevel(e.target.value)}>
                {ENTERED_LEVELS.map((l) => (
                  <option key={l} value={l}>
                    {t(`levels.${l}`)}
                  </option>
                ))}
              </select>
            </Field>
          )}
          <Field label={t('places.parent')} error={parentError}>
            <select className="field" value={parent} onChange={(e) => setParent(e.target.value)}>
              <option value="">—</option>
              {treeRows(places)
                .filter(({ node }) => !blocked.has(node.id))
                .map(({ node, depth }) => (
                  <option key={node.id} value={node.id}>
                    {'\u00a0\u00a0'.repeat(depth)}
                    {placeName(node, lang, mode)}
                  </option>
                ))}
            </select>
          </Field>
          {isSite && (
            <Field label={t('places.siteCode')} error={siteCodeError}>
              <input
                className="field mono"
                value={siteCode}
                maxLength={32}
                onChange={(e) => setSiteCode(e.target.value)}
              />
            </Field>
          )}
          {coded ? (
            <Field label={t(`levels.${level}`)}>
              <select
                className="field"
                value={code}
                disabled={list === null}
                onChange={(e) => setCode(e.target.value)}
              >
                <option value="">
                  {level === 'state' && !parentCountry ? t('places.pickCountryFirst') : t(`places.pick.${level}`)}
                </option>
                {choosable(list ?? [], places, lang).map((e) => (
                  <option key={e.code} value={e.code}>
                    {geoName(e, lang)}
                  </option>
                ))}
              </select>
            </Field>
          ) : (
            !(place && CODED.has(place.level)) && (
              <Field label={isNamed ? t('places.nameEn') : t('cis.columns.name')} error={nameError} action={bySource}>
                <input
                  className="field"
                  value={name}
                  maxLength={200}
                  disabled={owned}
                  onChange={(e) => setName(e.target.value)}
                />
              </Field>
            )
          )}
          {isNamed && (
            <Field label={t('places.nameLocal')} error={detailErrors.name_local}>
              <input className="field" value={details.name_local} maxLength={200} onChange={setDetail('name_local')} />
            </Field>
          )}
          {isSite && (
            <>
              <Field label={t('places.postalCode')} error={detailErrors.postal_code}>
                <input className="field mono" value={details.postal_code} maxLength={20} onChange={setDetail('postal_code')} />
              </Field>
              <Field label={t('places.status')} action={bySource}>
                <select
                  className="field"
                  value={status}
                  disabled={owned}
                  onChange={(e) => setStatus(e.target.value as PlaceStatus)}
                >
                  {PLACE_STATUSES.map((s) => (
                    <option key={s} value={s}>
                      {t(`places.statuses.${s}`)}
                    </option>
                  ))}
                </select>
              </Field>
              <Field label={t('places.address')} error={detailErrors.address} action={bySource}>
                <textarea
                  className="field"
                  rows={2}
                  value={details.address}
                  maxLength={500}
                  disabled={owned}
                  onChange={setDetail('address')}
                />
              </Field>
              <Field label={t('places.addressLocal')} error={detailErrors.address_local}>
                <textarea
                  className="field"
                  rows={2}
                  value={details.address_local}
                  maxLength={500}
                  onChange={setDetail('address_local')}
                />
              </Field>
              <Field label={t('places.timeZone')} error={detailErrors.time_zone} action={bySource}>
                <select className="field" value={details.time_zone} disabled={owned} onChange={setDetail('time_zone')}>
                  <option value="">—</option>
                  {/* A zone saved before the list arrived stays shown. */}
                  {details.time_zone && !zones.some((z) => z.zone === details.time_zone) && (
                    <option value={details.time_zone}>{zoneLabel(details.time_zone)}</option>
                  )}
                  {near.length > 0 && (
                    <optgroup label={t('places.zonesHere')}>
                      {near.map((z) => (
                        <option key={z.zone} value={z.zone}>
                          {zoneLabel(z.zone)}
                        </option>
                      ))}
                    </optgroup>
                  )}
                  <optgroup label={t('places.zonesAll')}>
                    {rest.map((z) => (
                      <option key={z.zone} value={z.zone}>
                        {zoneLabel(z.zone)}
                      </option>
                    ))}
                  </optgroup>
                </select>
              </Field>
              <Field label={t('places.latitude')} error={detailErrors.latitude} action={bySource}>
                <input
                  className="field mono"
                  inputMode="decimal"
                  value={details.latitude}
                  disabled={owned}
                  onChange={setDetail('latitude')}
                />
              </Field>
              <Field label={t('places.longitude')} error={detailErrors.longitude} action={bySource}>
                <input
                  className="field mono"
                  inputMode="decimal"
                  value={details.longitude}
                  disabled={owned}
                  onChange={setDetail('longitude')}
                />
              </Field>
            </>
          )}
          <FormError error={formError} />
        </Fields>
      </form>
    </Modal>
  );
}

/** The level a new place most likely is, given what it goes under. */
function nextLevel(parentLevel: string | undefined): string {
  switch (parentLevel) {
    case 'region':
      return 'country';
    case 'country':
      return 'state';
    case 'state':
      return 'site';
    case 'site':
      return 'building';
    case 'building':
      return 'room';
    default:
      return 'region';
  }
}
