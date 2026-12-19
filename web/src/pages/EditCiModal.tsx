// SPDX-License-Identifier: AGPL-3.0-only
// Change a CI's ledger fields. The dialog draws only the fields the CI's kind lets a person write
// (from the server's authority table, ADR-010) and sends only what changed. Retiring is a
// lifecycle like any other, and can be undone the same way.

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { treeRows } from '../components/ui/treeRows';
import { useNameMode } from '../lib/nameMode';
import { placeName } from '../lib/places';
import { changedFields, saveError, type CiDraft, type EditableField } from '../lib/ciForm';
import { updateCi, type Ci, type Place, type Team } from '../services/api';

export function EditCiModal({
  ci,
  fields,
  lifecycles,
  places,
  teams,
  onClose,
  onSaved,
}: {
  ci: Ci;
  fields: EditableField[];
  lifecycles: string[];
  places: Place[];
  teams: Team[];
  onClose: () => void;
  onSaved: (ci: Ci) => void;
}) {
  const { t, i18n } = useTranslation();
  const mode = useNameMode();
  const [draft, setDraft] = useState<CiDraft>({
    name: ci.name,
    lifecycle: ci.lifecycle,
    place_id: ci.place_id ?? '',
    owner_team_id: ci.owner_team_id ?? '',
  });
  const [busy, setBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const set = (k: keyof CiDraft) => (v: string) => setDraft((d) => ({ ...d, [k]: v }));

  const change = changedFields(ci, draft, fields);
  const ready =
    Object.keys(change).length > 0 && (!fields.includes('name') || draft.name.trim() !== '');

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
                value={draft.name}
                maxLength={200}
                onChange={(e) => set('name')(e.target.value)}
              />
            </Field>
          )}
          {fields.includes('lifecycle') && (
            <Field label={t('cis.columns.lifecycle')}>
              <select
                className="field"
                value={draft.lifecycle}
                onChange={(e) => set('lifecycle')(e.target.value)}
              >
                {lifecycles.map((l) => (
                  <option key={l} value={l}>
                    {t(`lifecycles.${l}`)}
                  </option>
                ))}
              </select>
            </Field>
          )}
          {fields.includes('place_id') && (
            <Field label={t('cis.columns.site')}>
              <select
                className="field"
                value={draft.place_id}
                onChange={(e) => set('place_id')(e.target.value)}
              >
                <option value="">—</option>
                {treeRows(places).map(({ node, depth }) => (
                  <option key={node.id} value={node.id}>
                    {'\u00a0\u00a0'.repeat(depth)}
                    {placeName(node, i18n.language, mode)}
                  </option>
                ))}
              </select>
            </Field>
          )}
          {fields.includes('owner_team_id') && (
            <Field
              label={t('cis.columns.owner')}
              action={teams.length === 0 ? <Link to="/settings?part=teams">{t('settings.addTeam')}</Link> : undefined}
            >
              <select
                className="field"
                value={draft.owner_team_id}
                onChange={(e) => set('owner_team_id')(e.target.value)}
              >
                <option value="">—</option>
                {teams.map((tm) => (
                  <option key={tm.id} value={tm.id}>
                    {tm.name}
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
