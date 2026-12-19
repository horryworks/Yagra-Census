// SPDX-License-Identifier: AGPL-3.0-only
// Sources: who feeds Census device facts. Today only "Manual entry" exists; Yagra, push sources
// and CSV arrive with the observation intake (ADR-005), and adding one comes with them.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '../components/ui/Button';
import { Card } from '../components/ui/Card';
import { Chip, ChipRow } from '../components/ui/Chip';
import { EmptyState } from '../components/ui/EmptyState';
import { Facts } from '../components/ui/Facts';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { listSources, type Source } from '../services/api';

export function SourcesPage() {
  const { t, i18n } = useTranslation();
  const [rows, setRows] = useState<Source[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setFailed(false);
    listSources()
      .then((r) => {
        if (live) setRows(r);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [attempt]);

  const when = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' });
  return (
    <Page layout="sections">
      <PageHeader title={t('nav.sources')} />
      {failed && (
        <EmptyState
          text={t('sources.failed')}
          action={
            <Button type="button" onClick={() => setAttempt((a) => a + 1)}>
              {t('actions.retry')}
            </Button>
          }
        />
      )}
      {rows?.map((s) => (
        <Card key={s.id} title={s.name}>
          <ChipRow>
            <Chip>{t(`deliveries.${s.delivery}`)}</Chip>
            {!s.enabled && <Chip>{t('sources.disabled')}</Chip>}
          </ChipRow>
          <Facts
            items={[
              { key: 'objects', label: t('sources.objects'), value: s.objects },
              { key: 'linked', label: t('sources.linked'), value: s.linked },
              {
                key: 'seen',
                label: t('sources.lastSeen'),
                value: s.last_seen ? when.format(new Date(s.last_seen)) : '—',
              },
              { key: 'precedence', label: t('sources.precedence'), value: s.precedence },
            ]}
          />
        </Card>
      ))}
    </Page>
  );
}
