// SPDX-License-Identifier: AGPL-3.0-only
// Add a service to a tier, or change one: name, criticality and owner team. The tier is the tab
// it was added from, and does not change afterwards (ADR-012).

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { saveError } from '../lib/ciForm';
import { createService, updateService, type Service, type Team } from '../services/api';

const CRITICALITIES = [1, 2, 3, 4, 5] as const;

export function ServiceModal({
  tier,
  teams,
  service,
  onClose,
  onSaved,
}: {
  /** The tier a new service goes in. */
  tier: string;
  teams: Team[];
  service?: Service;
  onClose: () => void;
  onSaved: (s: Service) => void;
}) {
  const { t } = useTranslation();
  const [name, setName] = useState(service?.name ?? '');
  const [criticality, setCriticality] = useState(service?.criticality ?? 3);
  const [owner, setOwner] = useState(service?.owner_team_id ?? '');
  const [busy, setBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);

  const submit = async () => {
    setBusy(true);
    setNameError(null);
    setFormError(null);
    const fields = { name: name.trim(), criticality, owner_team_id: owner || null };
    try {
      onSaved(
        service ? await updateService(service.id, fields) : await createService({ ...fields, tier }),
      );
    } catch (e) {
      const err = saveError(e, t);
      if (err.field === 'name') setNameError(err.message);
      else setFormError(err.message);
      setBusy(false);
    }
  };

  return (
    <Modal
      title={service ? t('services.edit') : t(`services.new.${tier}`)}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={name.trim() !== ''}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={service ? t('actions.save') : t('actions.register')}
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
          <Field label={t('cis.columns.name')} error={nameError}>
            <input className="field" value={name} maxLength={200} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label={t('services.criticality')}>
            <select
              className="field"
              value={criticality}
              onChange={(e) => setCriticality(Number(e.target.value))}
            >
              {CRITICALITIES.map((c) => (
                <option key={c} value={c}>
                  {t(`criticality.${c}`)}
                </option>
              ))}
            </select>
          </Field>
          <Field
            label={t('cis.columns.owner')}
            action={teams.length === 0 ? <Link to="/settings?part=teams">{t('settings.addTeam')}</Link> : undefined}
          >
            <select className="field" value={owner} onChange={(e) => setOwner(e.target.value)}>
              <option value="">—</option>
              {teams.map((tm) => (
                <option key={tm.id} value={tm.id}>
                  {tm.name}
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
