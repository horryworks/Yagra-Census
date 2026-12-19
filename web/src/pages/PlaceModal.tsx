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
import { choosable, geoName, placeName } from '../lib/places';
import {
  ApiError,
  createPlace,
  listCountries,
  listStates,
  updatePlace,
  type GeoEntry,
  type Place,
} from '../services/api';

/** The levels a person enters, top down. Cloud regions and zones come from observations. */
const ENTERED_LEVELS = ['region', 'country', 'state', 'site', 'building', 'room'] as const;
const CODED = new Set(['country', 'state']);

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
  const preset = places.find((p) => p.id === parentId);
  const [level, setLevel] = useState<string>(place?.level ?? nextLevel(preset?.level));
  const [name, setName] = useState(place?.name ?? '');
  const [code, setCode] = useState('');
  const [siteCode, setSiteCode] = useState(place?.site_code ?? '');
  const [siteCodeError, setSiteCodeError] = useState<string | null>(null);
  const [parent, setParent] = useState(place?.parent_id ?? parentId ?? '');
  const [list, setList] = useState<GeoEntry[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [parentError, setParentError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  // A place cannot move under itself or anything under it.
  const blocked = place ? subtree(places, place.id) : new Set<string>();
  const coded = !place && CODED.has(level);
  const isSite = (place?.level ?? level) === 'site';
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

  const ready = coded ? code !== '' : name.trim() !== '';

  const submit = async () => {
    setBusy(true);
    setNameError(null);
    setParentError(null);
    setSiteCodeError(null);
    setFormError(null);
    try {
      const saved = place
        ? await updatePlace(place.id, {
            ...(CODED.has(place.level) ? {} : { name: name.trim() }),
            ...(isSite ? { site_code: siteCode.trim() || null } : {}),
            parent_id: parent || null,
          })
        : await createPlace({
            level,
            ...(coded ? { code } : { name: name.trim() }),
            ...(isSite && siteCode.trim() ? { site_code: siteCode.trim() } : {}),
            parent_id: parent || null,
          });
      onSaved(saved);
    } catch (e) {
      const err = saveError(e, t);
      if (e instanceof ApiError && e.field === 'site_code') {
        setSiteCodeError(t(e.code === 'duplicate' ? 'places.siteCodeTaken' : 'places.siteCodeFormat'));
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
                    {placeName(node, lang)}
                  </option>
                ))}
            </select>
          </Field>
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
              <Field label={t('cis.columns.name')} error={nameError}>
                <input
                  className="field"
                  value={name}
                  maxLength={200}
                  onChange={(e) => setName(e.target.value)}
                />
              </Field>
            )
          )}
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
