// SPDX-License-Identifier: AGPL-3.0-only
// Add a service, or change one: tier, name, criticality, owner team and its parent in the tree.

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { subtree, treeRows } from '../components/ui/treeRows';
import { saveError } from '../lib/ciForm';
import {
  ApiError,
  createService,
  updateService,
  type Service,
  type Team,
} from '../services/api';

const TIERS = ['business', 'application', 'technical'] as const;
const CRITICALITIES = [1, 2, 3, 4, 5] as const;

export function ServiceModal({
  services,
  teams,
  service,
  parentId,
  onClose,
  onSaved,
}: {
  services: Service[];
  teams: Team[];
  service?: Service;
  parentId?: string | null;
  onClose: () => void;
  onSaved: (s: Service) => void;
}) {
  const { t } = useTranslation();
  const [tier, setTier] = useState(service?.tier ?? 'application');
  const [name, setName] = useState(service?.name ?? '');
  const [criticality, setCriticality] = useState(service?.criticality ?? 3);
  const [owner, setOwner] = useState(service?.owner_team_id ?? '');
  const [parent, setParent] = useState(service?.parent_id ?? parentId ?? '');
  const [busy, setBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const blocked = service ? subtree(services, service.id) : new Set<string>();

  const submit = async () => {
    setBusy(true);
    setNameError(null);
    setFormError(null);
    const fields = {
      tier,
      name: name.trim(),
      criticality,
      owner_team_id: owner || null,
      parent_id: parent || null,
    };
    try {
      onSaved(service ? await updateService(service.id, fields) : await createService(fields));
    } catch (e) {
      const err = saveError(e, t);
      if (err.field === 'name') setNameError(err.message);
      else if (e instanceof ApiError && e.field === 'parent_id') setFormError(t('services.badParent'));
      else setFormError(err.message);
      setBusy(false);
    }
  };

  return (
    <Modal
      title={service ? t('services.edit') : t('services.new')}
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
          <Field label={t('services.tier')}>
            <select className="field" value={tier} onChange={(e) => setTier(e.target.value)}>
              {TIERS.map((x) => (
                <option key={x} value={x}>
                  {t(`tiers.${x}`)}
                </option>
              ))}
            </select>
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
          <Field label={t('cis.columns.owner')}>
            <select className="field" value={owner} onChange={(e) => setOwner(e.target.value)}>
              <option value="">—</option>
              {teams.map((tm) => (
                <option key={tm.id} value={tm.id}>
                  {tm.name}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t('places.parent')}>
            <select className="field" value={parent} onChange={(e) => setParent(e.target.value)}>
              <option value="">—</option>
              {treeRows(services)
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
