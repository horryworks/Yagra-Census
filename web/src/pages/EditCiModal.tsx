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
import { customChange, customDraft, takes } from '../lib/customFields';
import { updateCi, type Ci, type CustomField, type Place, type Team } from '../services/api';

export function EditCiModal({
  ci,
  fields,
  custom,
  lifecycles,
  places,
  teams,
  onClose,
  onSaved,
}: {
  ci: Ci;
  fields: EditableField[];
  /** The custom fields the CI shows. One its kind no longer takes can only be cleared. */
  custom: CustomField[];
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
  const [customValues, setCustomValues] = useState(() => customDraft(ci.custom, custom));
  const [busy, setBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const set = (k: keyof CiDraft) => (v: string) => setDraft((d) => ({ ...d, [k]: v }));

  const customDiff = customChange(ci.custom, customValues, custom);
  const change = {
    ...changedFields(ci, draft, fields),
    ...(Object.keys(customDiff).length > 0 ? { custom: customDiff } : {}),
  };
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
              action={teams.length === 0 ? <Link to="/teams">{t('teams.add')}</Link> : undefined}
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
          {custom.map((f) => (
            <Field key={f.key} label={f.label}>
              {!takes(f, ci.kind) ? (
                <select
                  className="field"
                  value={customValues[f.key] ?? ''}
                  onChange={(e) => setCustomValues((c) => ({ ...c, [f.key]: e.target.value }))}
                >
                  <option value="">—</option>
                  <option value={String(ci.custom[f.key])}>{String(ci.custom[f.key])}</option>
                </select>
              ) : f.format === 'list' ? (
                <select
                  className="field"
                  value={customValues[f.key] ?? ''}
                  onChange={(e) => setCustomValues((c) => ({ ...c, [f.key]: e.target.value }))}
                >
                  <option value="">—</option>
                  {f.choices.map((c) => (
                    <option key={c} value={c}>
                      {c}
                    </option>
                  ))}
                </select>
              ) : (
                <input
                  className="field"
                  type={f.format === 'date' ? 'date' : 'text'}
                  inputMode={f.format === 'number' ? 'decimal' : undefined}
                  value={customValues[f.key] ?? ''}
                  onChange={(e) => setCustomValues((c) => ({ ...c, [f.key]: e.target.value }))}
                />
              )}
            </Field>
          ))}
          <FormError error={formError} />
        </Fields>
        {/* With more than one text field, Enter submits only through a submit button. */}
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}
