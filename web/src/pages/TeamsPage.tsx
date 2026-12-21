// SPDX-License-Identifier: AGPL-3.0-only
// Teams (ADR-016): the list of teams beside the selected one, which shows what it owns and who
// is in it. A person is added from People; here they join or leave the team. The selection is in
// the URL (`?id=`), so a link can open one.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Card } from '../components/ui/Card';
import { FilteredTable } from '../components/ui/FilteredTable';
import { EmptyState } from '../components/ui/EmptyState';
import { Facts } from '../components/ui/Facts';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { SplitPane } from '../components/ui/SplitPane';
import { TreeList } from '../components/ui/TreeList';
import { saveError } from '../lib/ciForm';
import { pickName, useNameMode } from '../lib/nameMode';
import {
  addTeam,
  addTeamMember,
  listPeople,
  listTeams,
  removeTeamMember,
  renameTeam,
  type Person,
  type Team,
} from '../services/api';
import './CiDetailPage.css';
import './TwoPane.css';
import { useCan } from '../components/shell/sessionContext';

export function TeamsPage() {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const [params, setParams] = useSearchParams();
  const [teams, setTeams] = useState<Team[] | null>(null);
  const [people, setPeople] = useState<Person[]>([]);
  const [failed, setFailed] = useState(false);
  const [modal, setModal] = useState<'add' | 'edit' | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    Promise.all([listTeams(), listPeople()])
      .then(([tm, p]) => {
        if (!live) return;
        setTeams(tm);
        setPeople(p);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [attempt]);

  const selectedId = params.get('id') ?? teams?.[0]?.id ?? null;
  const selected = teams?.find((x) => x.id === selectedId) ?? null;
  const select = (id: string) => setParams({ id }, { replace: true });
  const reload = () => setAttempt((a) => a + 1);

  const addButton = (
    <Button type="button" variant="primary" onClick={() => setModal('add')}>
      {t('teams.add')}
    </Button>
  );

  let body;
  if (failed) {
    body = (
      <EmptyState
        text={t('errors.unreachable')}
        action={
          <Button type="button" onClick={reload}>
            {t('actions.retry')}
          </Button>
        }
      />
    );
  } else if (teams && teams.length === 0) {
    body = <EmptyState text={t('teams.none')} action={canEdit ? addButton : undefined} />;
  } else if (teams) {
    body = (
      <SplitPane
        storageKey="census.teams.treeWidth"
        handleLabel={t('split.resize')}
        left={
          <Card title={t('nav.teams')}>
            <TreeList
              label={t('nav.teams')}
              storageKey="census.teams.treeClosed"
              nodes={teams.map((x) => ({ ...x, parent_id: null }))}
              selected={selectedId}
              onSelect={select}
              render={(x) => (
                <>
                  <span className="two-pane-grow" title={x.name}>
                    {x.name}
                  </span>
                  <span className="muted">{x.member_count}</span>
                </>
              )}
            />
          </Card>
        }
        right={
          selected && (
            <TeamDetail
              key={selected.id}
              team={selected}
              people={people}
              onEdit={() => setModal('edit')}
              onChanged={reload}
            />
          )
        }
      />
    );
  }

  return (
    <Page layout="sections">
      <PageHeader title={t('nav.teams')} actions={canEdit && teams && teams.length > 0 && addButton} />
      {body}
      {modal && (
        <TeamModal
          team={modal === 'edit' ? (selected ?? undefined) : undefined}
          onClose={() => setModal(null)}
          onSaved={(x) => {
            setModal(null);
            select(x.id);
            reload();
          }}
        />
      )}
    </Page>
  );
}

function TeamDetail({
  team,
  people,
  onEdit,
  onChanged,
}: {
  team: Team;
  people: Person[];
  onEdit: () => void;
  onChanged: () => void;
}) {
  const { t } = useTranslation();
  const canEdit = useCan('edit_ledger');
  const mode = useNameMode();
  const [pick, setPick] = useState('');
  const [error, setError] = useState<string | null>(null);
  const members = people.filter((p) => p.team_ids.includes(team.id));
  const choices = people.filter((p) => !p.team_ids.includes(team.id));
  const nameOf = (p: Person) => pickName(p.name, p.name_local, mode) ?? p.name;

  const act = async (fn: () => Promise<void>) => {
    setError(null);
    try {
      await fn();
      setPick('');
      onChanged();
    } catch (e) {
      setError(saveError(e, t).message);
    }
  };

  return (
    <div className="two-pane-detail">
      <Card
        title={team.name}
        actions={
          canEdit && (
            <Button type="button" variant="ghost" onClick={onEdit}>
              {t('actions.edit')}
            </Button>
          )
        }
      >
        <Facts
          items={[
            {
              key: 'cis',
              label: t('teams.ownedItems'),
              value: <Link to={`/cis?owner_team_id=${team.id}`}>{team.ci_count}</Link>,
            },
            { key: 'services', label: t('nav.services'), value: team.service_count },
          ]}
        />
      </Card>
      <Card title={t('teams.members')}>
        {!canEdit ? null : people.length === 0 ? (
          <Link to="/people">{t('people.add')}</Link>
        ) : (
          <div className="ci-inline-form">
            <select
              className="field"
              aria-label={t('teams.pickPerson')}
              value={pick}
              onChange={(e) => setPick(e.target.value)}
            >
              <option value="">{t('teams.pickPerson')}</option>
              {choices.map((p) => (
                <option key={p.id} value={p.id}>
                  {nameOf(p)}
                </option>
              ))}
            </select>
            <Button type="button" disabled={!pick} onClick={() => void act(() => addTeamMember(team.id, pick))}>
              {t('actions.addShort')}
            </Button>
          </div>
        )}
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <FilteredTable
          id="team-members"
          rows={members}
          rowKey={(p) => p.id}
          columns={[
            { key: 'name', header: t('cis.columns.name'), width: 'minmax(120px, 2fr)', cell: nameOf },
            { key: 'email', header: t('people.email'), width: 'minmax(140px, 2fr)', cell: (p) => p.email ?? '—' },
            {
              key: 'remove',
              header: '',
              width: '96px',
              cell: (p) =>
                canEdit && (
                  <Button type="button" variant="ghost" onClick={() => void act(() => removeTeamMember(team.id, p.id))}>
                    {t('actions.remove')}
                  </Button>
                ),
            },
          ]}
          empty={<EmptyState text={t('teams.noMembers')} />}
        />
      </Card>
    </div>
  );
}

function TeamModal({ team, onClose, onSaved }: { team?: Team; onClose: () => void; onSaved: (x: Team) => void }) {
  const { t } = useTranslation();
  const [name, setName] = useState(team?.name ?? '');
  const [busy, setBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const ready = name.trim() !== '';

  const submit = async () => {
    setBusy(true);
    setNameError(null);
    setFormError(null);
    try {
      onSaved(team ? await renameTeam(team.id, name.trim()) : await addTeam(name.trim()));
    } catch (e) {
      const err = saveError(e, t);
      if (err.field === 'name') setNameError(err.message);
      else setFormError(err.message);
      setBusy(false);
    }
  };

  return (
    <Modal
      title={team ? t('teams.edit') : t('teams.new')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={ready}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={team ? t('actions.save') : t('actions.register')}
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
          <Field label={t('cis.columns.name')} error={nameError}>
            <input className="field" value={name} maxLength={200} onChange={(e) => setName(e.target.value)} />
          </Field>
          <FormError error={formError} />
        </Fields>
      </form>
    </Modal>
  );
}
