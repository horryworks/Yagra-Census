// SPDX-License-Identifier: AGPL-3.0-only
// Change a CI's ledger fields. The dialog draws only the fields the CI's kind lets a person write
// (from the server's authority table) and sends only what changed. Retiring is a lifecycle like
// any other, and can be undone the same way.

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { changedFields, saveError, type EditableField } from '../lib/ciForm';
import { updateCi, type Ci } from '../services/api';

export function EditCiModal({
  ci,
  fields,
  lifecycles,
  onClose,
  onSaved,
}: {
  ci: Ci;
  fields: EditableField[];
  lifecycles: string[];
  onClose: () => void;
  onSaved: (ci: Ci) => void;
}) {
  const { t } = useTranslation();
  const [name, setName] = useState(ci.name);
  const [lifecycle, setLifecycle] = useState(ci.lifecycle);
  const [busy, setBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);

  const change = changedFields(ci, { name, lifecycle }, fields);
  const ready = Object.keys(change).length > 0 && (!fields.includes('name') || name.trim() !== '');

  const submit = async () => {
    setBusy(true);
    setNameError(null);
    setFormError(null);
    try {
      onSaved(await updateCi(ci.id, change));
    } catch (e) {
      const err = saveError(e, t);
      if (err.field === 'name') setNameError(err.message);
      else setFormError(err.message);
      setBusy(false);
    }
  };

  return (
    <Modal
      title={t('ci.edit')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={ready}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={t('actions.save')}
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
          {fields.includes('name') && (
            <Field label={t('cis.columns.name')} error={nameError}>
              <input
                className="field"
                value={name}
                maxLength={200}
                onChange={(e) => setName(e.target.value)}
              />
            </Field>
          )}
          {fields.includes('lifecycle') && (
            <Field label={t('cis.columns.lifecycle')}>
              <select
                className="field"
                value={lifecycle}
                onChange={(e) => setLifecycle(e.target.value)}
              >
                {lifecycles.map((l) => (
                  <option key={l} value={l}>
                    {t(`lifecycles.${l}`)}
                  </option>
                ))}
              </select>
            </Field>
          )}
          <FormError error={formError} />
        </Fields>
      </form>
    </Modal>
  );
}
