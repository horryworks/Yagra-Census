// SPDX-License-Identifier: AGPL-3.0-only
// Vendors: carriers, maintenance vendors, resellers and makers, each with a free-text support
// contact (ADR-011). Was a part of Settings until ADR-016 gave it its own place in the menu.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { FilteredTable } from '../components/ui/FilteredTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { isComposing } from '../lib/ime';
import { saveError } from '../lib/ciForm';
import { addParty, listParties, updateParty, type Party } from '../services/api';
import { AddByName } from './PlacesPage';
import './TwoPane.css';
import { useCan } from '../components/shell/sessionContext';

export function VendorsPage() {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [rows, setRows] = useState<Party[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    listParties()
      .then(setRows)
      .catch(() => setError(t('errors.unreachable')));
  }, [attempt, t]);
  const reload = () => setAttempt((a) => a + 1);

  return (
    <Page layout="list">
      <PageHeader title={t('nav.items.vendors')} />
      {canEdit && (
        <AddByName
          label={t('vendors.name')}
          button={t('vendors.add')}
          onAdd={async (name) => {
            await addParty({ name });
            reload();
          }}
        />
      )}
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <FilteredTable
        id="vendors"
        rows={rows ?? []}
        rowKey={(r) => r.id}
        columns={[
          {
            key: 'name',
            header: t('cis.columns.name'),
            width: 'minmax(200px, 2fr)',
            cell: (r) => (
              <Rename
                value={r.name}
                label={t('vendors.name')}
                onSave={async (name) => {
                  await updateParty(r.id, { name });
                  reload();
                }}
              />
            ),
            text: (r) => r.name,
          },
          {
            key: 'support',
            header: t('vendors.support'),
            width: 'minmax(220px, 3fr)',
            cell: (r) => (
              <Rename
                value={r.support ?? ''}
                label={t('vendors.support')}
                allowEmpty
                onSave={async (support) => {
                  await updateParty(r.id, { support: support || null });
                  reload();
                }}
              />
            ),
            text: (r) => r.support,
          },
        ]}
        empty={rows === null ? null : <EmptyState text={t('vendors.none')} />}
      />
    </Page>
  );
}

/** A value shown as text, edited in place: press it, type, Enter saves, Escape cancels. */
function Rename({
  value,
  label,
  allowEmpty,
  onSave,
}: {
  value: string;
  label: string;
  allowEmpty?: boolean;
  onSave: (v: string) => Promise<void>;
}) {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(value);
  const [error, setError] = useState<string | null>(null);
  if (!canEdit) return value ? <>{value}</> : <span className="muted">—</span>;
  if (!editing) {
    return (
      <button
        type="button"
        className="inline-edit"
        aria-label={t('vendors.editValue', { label })}
        onClick={() => {
          setDraft(value);
          setError(null);
          setEditing(true);
        }}
      >
        {value || <span className="muted">—</span>}
      </button>
    );
  }
  const save = async () => {
    const v = draft.trim();
    if (v === value) return setEditing(false);
    if (!v && !allowEmpty) return;
    try {
      await onSave(v);
      setEditing(false);
    } catch (e) {
      setError(saveError(e, t).message);
    }
  };
  return (
    <span className="inline-edit-box">
      <input
        className="field"
        aria-label={label}
        value={draft}
        autoFocus
        aria-invalid={error ? true : undefined}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          if (isComposing(e.nativeEvent)) return;
          if (e.key === 'Enter') void save();
          if (e.key === 'Escape') setEditing(false);
        }}
        onBlur={() => void save()}
      />
      {error && <span className="field-error">{error}</span>}
    </span>
  );
}
