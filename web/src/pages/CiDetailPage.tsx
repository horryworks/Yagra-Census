// SPDX-License-Identifier: AGPL-3.0-only
// One configuration item: its ledger fields, and "Edit" when its kind lets a person write any.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link, useParams } from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Card } from '../components/ui/Card';
import { EmptyState } from '../components/ui/EmptyState';
import { Facts, type Fact } from '../components/ui/Facts';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { editableFields } from '../lib/ciForm';
import { ApiError, getCi, getCiVocabulary, type Ci, type CiVocabulary } from '../services/api';
import { EditCiModal } from './EditCiModal';

type Load =
  | { state: 'loading' }
  | { state: 'missing' }
  | { state: 'failed' }
  | { state: 'ready'; ci: Ci; vocab: CiVocabulary };

export function CiDetailPage() {
  const { id = '' } = useParams();
  const { t, i18n } = useTranslation();
  const [load, setLoad] = useState<Load>({ state: 'loading' });
  const [editing, setEditing] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setLoad({ state: 'loading' });
    Promise.all([getCi(id), getCiVocabulary()])
      .then(([ci, vocab]) => {
        if (live) setLoad({ state: 'ready', ci, vocab });
      })
      .catch((e: unknown) => {
        if (!live) return;
        // A malformed id is refused by the path extractor before the handler runs (400).
        const missing = e instanceof ApiError && (e.status === 404 || e.status === 400);
        setLoad({ state: missing ? 'missing' : 'failed' });
      });
    return () => {
      live = false;
    };
  }, [id, attempt]);

  const trail = [{ label: t('nav.cis'), to: '/cis' }];

  if (load.state !== 'ready') {
    return (
      <Page layout="sections">
        <PageHeader title={load.state === 'loading' ? '' : t('nav.cis')} trail={trail} />
        {load.state === 'missing' && (
          <EmptyState text={t('ci.missing')} action={<Link to="/cis">{t('ci.backToList')}</Link>} />
        )}
        {load.state === 'failed' && (
          <EmptyState
            text={t('ci.failed')}
            action={
              <Button type="button" onClick={() => setAttempt((a) => a + 1)}>
                {t('actions.retry')}
              </Button>
            }
          />
        )}
      </Page>
    );
  }

  const { ci, vocab } = load;
  const fields = editableFields(vocab, ci.kind);
  const when = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' });
  const none = <span className="muted">—</span>;
  const facts: Fact[] = [
    { key: 'kind', label: t('cis.columns.kind'), value: t(`kinds.${ci.kind}`) },
    { key: 'lifecycle', label: t('cis.columns.lifecycle'), value: t(`lifecycles.${ci.lifecycle}`) },
    { key: 'review', label: t('cis.columns.review'), value: t(`review.${ci.review}`) },
    { key: 'place', label: t('ci.place'), value: ci.place_id ? <span className="mono">{ci.place_id}</span> : none },
    { key: 'team', label: t('ci.team'), value: ci.owner_team_id ? <span className="mono">{ci.owner_team_id}</span> : none },
    { key: 'created', label: t('ci.created'), value: when.format(new Date(ci.created_at)) },
    { key: 'updated', label: t('cis.columns.updated'), value: when.format(new Date(ci.updated_at)) },
  ];
  if (ci.retired_at) {
    facts.push({ key: 'retired', label: t('ci.retired'), value: when.format(new Date(ci.retired_at)) });
  }

  return (
    <Page layout="sections">
      <PageHeader
        title={ci.name}
        trail={trail}
        actions={
          fields.length > 0 && (
            <Button type="button" onClick={() => setEditing(true)}>
              {t('actions.edit')}
            </Button>
          )
        }
      />
      <Card title={t('ci.ledger')}>
        <Facts items={facts} />
      </Card>
      {editing && (
        <EditCiModal
          ci={ci}
          fields={fields}
          lifecycles={vocab.lifecycles}
          onClose={() => setEditing(false)}
          onSaved={(saved) => {
            setEditing(false);
            setLoad({ state: 'ready', ci: saved, vocab });
          }}
        />
      )}
    </Page>
  );
}
