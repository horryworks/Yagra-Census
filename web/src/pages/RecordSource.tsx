// SPDX-License-Identifier: AGPL-3.0-only
// "◉ NetBox · 2 hours ago": the source a site, prefix or address comes from (ADR-019). A value a
// source fills is never shown without where and when (ADR-010). Once the source stops sending
// it, the tag says since when, and the record is the ledger's again.

import { useTranslation } from 'react-i18next';
import { ago } from '../lib/freshness';
import type { RecordSource } from '../services/api';
import './RecordSource.css';

export function RecordSourceTag({ source, when = true }: { source: RecordSource | null; when?: boolean }) {
  const { t, i18n } = useTranslation();
  if (!source) return <span className="muted">{t('ipam.enteredHere')}</span>;
  const now = new Date();
  const at = source.gone_at
    ? t('ci.goneSince', { when: ago(new Date(source.gone_at), now, i18n.language) })
    : ago(new Date(source.last_seen), now, i18n.language);
  return (
    <span className="record-source">
      <span className="observed-mark" aria-hidden="true">
        ◉
      </span>{' '}
      {source.name}
      {when && <span className="muted"> · {at}</span>}
    </span>
  );
}
