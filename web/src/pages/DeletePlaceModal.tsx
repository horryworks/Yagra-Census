// SPDX-License-Identifier: AGPL-3.0-only
// Confirm removing a place. The one sentence in the body is the consequence: it cannot be undone.
// A place that still holds something is refused by the server, and the error names what to move.

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { saveError } from '../lib/ciForm';
import { ApiError, deletePlace, type Place } from '../services/api';

export function DeletePlaceModal({
  place,
  name,
  onClose,
  onDeleted,
}: {
  place: Place;
  /** The place's name as the screen shows it. */
  name: string;
  onClose: () => void;
  onDeleted: () => void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [blockedBy, setBlockedBy] = useState<string | null>(null);

  const submit = async () => {
    setBusy(true);
    setError(null);
    setBlockedBy(null);
    try {
      await deletePlace(place.id);
      onDeleted();
    } catch (e) {
      if (e instanceof ApiError && e.code === 'place_not_empty' && e.field) {
        setBlockedBy(e.field);
      } else {
        setError(saveError(e, t).message);
      }
      setBusy(false);
    }
  };

  return (
    <Modal
      title={t('places.deleteTitle', { name })}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={blockedBy === null}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={t('actions.delete')}
          variant="danger"
        />
      }
    >
      <Fields>
        <p>{t('places.deleteConsequence')}</p>
        {blockedBy && (
          <p className="form-error" role="alert">
            {t(`places.notEmpty.${blockedBy}`)}{' '}
            {blockedBy === 'cis' && <Link to={`/cis?place_id=${place.id}`}>{t('nav.cis')}</Link>}
            {blockedBy === 'prefixes' && (
              <Link to="/ipam/prefixes">{t('nav.items.prefixes')}</Link>
            )}
          </p>
        )}
        <FormError error={error} />
      </Fields>
    </Modal>
  );
}
