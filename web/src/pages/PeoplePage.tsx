// SPDX-License-Identifier: AGPL-3.0-only
// People (ADR-016): entered by hand until an IdP is imported. A person's teams are shown here and
// changed on Teams, where a person joins or leaves one.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Chip, ChipRow } from '../components/ui/Chip';
import { FilteredTable } from '../components/ui/FilteredTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { saveError } from '../lib/ciForm';
import { RecordSourceTag } from './RecordSource';
import { ApiError, addPerson, listPeople, listTeams, updatePerson, type Person, type Team } from '../services/api';
import './TwoPane.css';
import { useCan } from '../components/shell/sessionContext';

export function PeoplePage() {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [people, setPeople] = useState<Person[] | null>(null);
  const [teams, setTeams] = useState<Team[]>([]);
  const [failed, setFailed] = useState(false);
  const [editing, setEditing] = useState<Person | 'new' | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    Promise.all([listPeople(), listTeams()])
      .then(([p, tm]) => {
        if (!live) return;
        setPeople(p);
        setTeams(tm);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [attempt]);

  const reload = () => setAttempt((a) => a + 1);
  const teamNames = new Map(teams.map((x) => [x.id, x.name]));
  const addButton = (
    <Button type="button" variant="primary" onClick={() => setEditing('new')}>
      {t('people.add')}
    </Button>
  );

  return (
    <Page layout="list">
      <PageHeader title={t('nav.items.people')} actions={canEdit ? addButton : undefined} />
      <FilteredTable
        id="people"
        rows={people ?? []}
        rowKey={(p) => p.id}
        columns={[
          {
            key: 'name',
            header: t('people.nameEn'),
            width: 'minmax(180px, 2fr)',
            cell: (p) =>
              canEdit ? (
                <button type="button" className="inline-edit" onClick={() => setEditing(p)}>
                  {p.name}
                </button>
              ) : (
                p.name
              ),
            text: (p) => p.name,
          },
          {
            key: 'local',
            header: t('people.nameLocal'),
            width: 'minmax(140px, 1.5fr)',
            cell: (p) => p.name_local ?? '—',
          },
          { key: 'email', header: t('people.email'), width: 'minmax(200px, 2fr)', cell: (p) => p.email ?? '—' },
          {
            key: 'source',
            header: t('ipam.source'),
            width: 'minmax(140px, 1fr)',
            cell: (p) => <RecordSourceTag source={p.source} when={false} />,
            text: (p) => p.source?.name ?? t('ipam.enteredHere'),
          },
          {
            key: 'teams',
            header: t('nav.teams'),
            width: 'minmax(200px, 2fr)',
            cell: (p) =>
              p.team_ids.length === 0 ? (
                '—'
              ) : (
                <ChipRow>
                  {p.team_ids.map((id) => (
                    <Chip key={id}>
                      <Link to={`/teams?id=${id}`}>{teamNames.get(id) ?? '—'}</Link>
                    </Chip>
                  ))}
                </ChipRow>
              ),
            text: (p) => p.team_ids.map((id) => teamNames.get(id) ?? '').join(' '),
          },
        ]}
        empty={
          failed ? (
            <EmptyState
              text={t('errors.unreachable')}
              action={
                <Button type="button" onClick={reload}>
                  {t('actions.retry')}
                </Button>
              }
            />
          ) : people === null ? null : (
            <EmptyState text={t('people.none')} action={addButton} />
          )
        }
      />
      {editing && (
        <PersonModal
          person={editing === 'new' ? undefined : editing}
          onClose={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            reload();
          }}
        />
      )}
    </Page>
  );
}

type Draft = Record<'name' | 'name_local' | 'email', string>;

function PersonModal({ person, onClose, onSaved }: { person?: Person; onClose: () => void; onSaved: () => void }) {
  const { t } = useTranslation();
  // Name and address are the identity source's while it sends this person.
  const owned = !!person?.source && !person.source.gone_at;
  const [draft, setDraft] = useState<Draft>({
    name: person?.name ?? '',
    name_local: person?.name_local ?? '',
    email: person?.email ?? '',
  });
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<Partial<Draft>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const ready = draft.name.trim() !== '';
  const set = (k: keyof Draft) => (e: { target: { value: string } }) =>
    setDraft((d) => ({ ...d, [k]: e.target.value }));

  const submit = async () => {
    setBusy(true);
    setErrors({});
    setFormError(null);
    const fields = {
      name: draft.name.trim(),
      name_local: draft.name_local.trim() || null,
      email: draft.email.trim() || null,
    };
    try {
      if (person) await updatePerson(person.id, fields);
      else await addPerson(fields);
      onSaved();
    } catch (e) {
      if (e instanceof ApiError && e.field === 'email') {
        setErrors({ email: t(e.code === 'duplicate' ? 'people.emailTaken' : 'people.emailFormat') });
      } else if (e instanceof ApiError && e.field === 'name_local') {
        setErrors({ name_local: t('people.badLocal') });
      } else {
        const err = saveError(e, t);
        if (err.field === 'name') setErrors({ name: err.message });
        else setFormError(err.message);
      }
      setBusy(false);
    }
  };

  return (
    <Modal
      title={person ? t('people.edit') : t('people.new')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={ready}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={person ? t('actions.save') : t('actions.register')}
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
          <Field label={t('people.nameEn')} error={errors.name}>
            <input className="field" value={draft.name} maxLength={200} disabled={owned} onChange={set('name')} />
          </Field>
          <Field label={t('people.nameLocal')} error={errors.name_local}>
            <input className="field" value={draft.name_local} maxLength={200} onChange={set('name_local')} />
          </Field>
          <Field label={t('people.email')} error={errors.email}>
            <input
              className="field"
              type="email"
              placeholder="name@example.com"
              value={draft.email}
              maxLength={254}
              disabled={owned}
              onChange={set('email')}
            />
          </Field>
          <FormError error={formError} />
        </Fields>
      </form>
    </Modal>
  );
}
