// SPDX-License-Identifier: AGPL-3.0-only
// Register one CI by hand. Only the kinds a person may create are offered (a PC or a cloud
// resource exists only because a source saw it), and the list comes from the server.

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { creatableKinds, saveError, startingLifecycles } from '../lib/ciForm';
import { createCi, type Ci, type CiVocabulary } from '../services/api';

export function NewCiModal({
  vocab,
  initialKind,
  onClose,
  onCreated,
}: {
  vocab: CiVocabulary;
  /** The kind the list is showing, when it is one a person may create. */
  initialKind?: string;
  onClose: () => void;
  onCreated: (ci: Ci) => void;
}) {
  const { t } = useTranslation();
  const kinds = creatableKinds(vocab);
  const [kind, setKind] = useState(initialKind && kinds.includes(initialKind) ? initialKind : kinds[0]);
  const [name, setName] = useState('');
  const [lifecycle, setLifecycle] = useState('active');
  const [busy, setBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);

  const submit = async () => {
    setBusy(true);
    setNameError(null);
    setFormError(null);
    try {
      onCreated(await createCi({ kind, name: name.trim(), lifecycle }));
    } catch (e) {
      const err = saveError(e, t);
      if (err.field === 'name') setNameError(err.message);
      else setFormError(err.message);
      setBusy(false);
    }
  };

  return (
    <Modal
      title={t('cis.new')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={name.trim() !== ''}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={t('actions.register')}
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
          <Field label={t('cis.columns.kind')}>
            <select className="field" value={kind} onChange={(e) => setKind(e.target.value)}>
              {kinds.map((k) => (
                <option key={k} value={k}>
                  {t(`kinds.${k}`)}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t('cis.columns.name')} error={nameError}>
            <input
              className="field"
              value={name}
              maxLength={200}
              onChange={(e) => setName(e.target.value)}
            />
          </Field>
          <Field label={t('cis.columns.lifecycle')}>
            <select className="field" value={lifecycle} onChange={(e) => setLifecycle(e.target.value)}>
              {startingLifecycles(vocab).map((l) => (
                <option key={l} value={l}>
                  {t(`lifecycles.${l}`)}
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
