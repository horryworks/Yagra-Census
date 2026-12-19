// SPDX-License-Identifier: AGPL-3.0-only
// Settings, split by a sub-menu (the mock): Teams and Vendors for now. The part is in the URL
// (`?part=`), so a link can open one.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useSearchParams } from 'react-router-dom';
import { DataTable } from '../components/ui/DataTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { SubNav, WithSubNav } from '../components/ui/SubNav';
import { saveError } from '../lib/ciForm';
import {
  addParty,
  addTeam,
  listParties,
  listTeams,
  renameTeam,
  updateParty,
  type Party,
  type Team,
} from '../services/api';
import { AddByName } from './PlacesPage';
import './TwoPane.css';

const PARTS = ['teams', 'vendors'] as const;
type Part = (typeof PARTS)[number];

export function SettingsPage() {
  const { t } = useTranslation();
  const [params, setParams] = useSearchParams();
  const asked = params.get('part');
  const part: Part = PARTS.includes(asked as Part) ? (asked as Part) : 'teams';
  return (
    <Page layout="sections">
      <PageHeader title={t('nav.settings')} />
      <WithSubNav
        nav={
          <SubNav
            label={t('settings.label')}
            items={PARTS.map((p) => ({ key: p, label: t(`settings.${p}`) }))}
            current={part}
            onSelect={(k) => setParams({ part: k }, { replace: true })}
          />
        }
      >
        {part === 'teams' ? <Teams /> : <Vendors />}
      </WithSubNav>
    </Page>
  );
}

function Teams() {
  const { t } = useTranslation();
  const [rows, setRows] = useState<Team[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    listTeams()
      .then(setRows)
      .catch(() => setError(t('errors.unreachable')));
  }, [attempt, t]);
  const reload = () => setAttempt((a) => a + 1);

  return (
    <>
      <AddByName
        label={t('settings.teamName')}
        button={t('settings.addTeam')}
        onAdd={async (name) => {
          await addTeam(name);
          reload();
        }}
      />
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <DataTable
        id="teams"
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
                label={t('settings.teamName')}
                onSave={async (name) => {
                  await renameTeam(r.id, name);
                  reload();
                }}
              />
            ),
          },
          { key: 'cis', header: t('settings.ownedItems'), width: 'minmax(120px, 1fr)', cell: (r) => r.ci_count },
          { key: 'services', header: t('nav.services'), width: 'minmax(120px, 1fr)', cell: (r) => r.service_count },
        ]}
        empty={rows === null ? null : <EmptyState text={t('settings.noTeams')} />}
      />
    </>
  );
}

function Vendors() {
  const { t } = useTranslation();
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
    <>
      <AddByName
        label={t('settings.vendorName')}
        button={t('settings.addVendor')}
        onAdd={async (name) => {
          await addParty({ name });
          reload();
        }}
      />
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <DataTable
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
                label={t('settings.vendorName')}
                onSave={async (name) => {
                  await updateParty(r.id, { name });
                  reload();
                }}
              />
            ),
          },
          {
            key: 'support',
            header: t('settings.support'),
            width: 'minmax(220px, 3fr)',
            cell: (r) => (
              <Rename
                value={r.support ?? ''}
                label={t('settings.support')}
                allowEmpty
                onSave={async (support) => {
                  await updateParty(r.id, { support: support || null });
                  reload();
                }}
              />
            ),
          },
        ]}
        empty={rows === null ? null : <EmptyState text={t('settings.noVendors')} />}
      />
    </>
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
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(value);
  const [error, setError] = useState<string | null>(null);
  if (!editing) {
    return (
      <button
        type="button"
        className="inline-edit"
        aria-label={t('settings.editValue', { label })}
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
          if (e.key === 'Enter') void save();
          if (e.key === 'Escape') setEditing(false);
        }}
        onBlur={() => void save()}
      />
      {error && <span className="field-error">{error}</span>}
    </span>
  );
}
