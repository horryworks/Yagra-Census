// SPDX-License-Identifier: AGPL-3.0-only
// Add a place, or rename / move one. Which level may sit under which is the server's rule; a
// refused parent comes back as an error on that field.

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { subtree, treeRows } from '../components/ui/treeRows';
import { saveError } from '../lib/ciForm';
import { ApiError, createPlace, updatePlace, type Place } from '../services/api';

/** The levels a person enters. Cloud regions and zones come from observations. */
const ENTERED_LEVELS = ['region', 'site', 'building', 'room'] as const;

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
  const { t } = useTranslation();
  const [level, setLevel] = useState<string>(place?.level ?? 'site');
  const [name, setName] = useState(place?.name ?? '');
  const [parent, setParent] = useState(place?.parent_id ?? parentId ?? '');
  const [busy, setBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [parentError, setParentError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  // A place cannot move under itself or anything under it.
  const blocked = place ? subtree(places, place.id) : new Set<string>();

  const submit = async () => {
    setBusy(true);
    setNameError(null);
    setParentError(null);
    setFormError(null);
    try {
      const saved = place
        ? await updatePlace(place.id, { name: name.trim(), parent_id: parent || null })
        : await createPlace({ level, name: name.trim(), parent_id: parent || null });
      onSaved(saved);
    } catch (e) {
      const err = saveError(e, t);
      if (err.field === 'name') setNameError(err.message);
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
          canSubmit={name.trim() !== ''}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={place ? t('actions.save') : t('actions.register')}
        />
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (name.trim() !== '' && !busy) void submit();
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
          <Field label={t('cis.columns.name')} error={nameError}>
            <input
              className="field"
              value={name}
              maxLength={200}
              onChange={(e) => setName(e.target.value)}
            />
          </Field>
          <Field label={t('places.parent')} error={parentError}>
            <select className="field" value={parent} onChange={(e) => setParent(e.target.value)}>
              <option value="">—</option>
              {treeRows(places)
                .filter(({ node }) => !blocked.has(node.id))
                .map(({ node, depth }) => (
                  <option key={node.id} value={node.id}>
                    {'\u00a0\u00a0'.repeat(depth)}
                    {node.name}
                  </option>
                ))}
            </select>
          </Field>
          <FormError error={formError} />
        </Fields>
      </form>
    </Modal>
  );
}
