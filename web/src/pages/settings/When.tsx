// SPDX-License-Identifier: AGPL-3.0-only
import { useTranslation } from 'react-i18next';
import { ago } from '../../lib/freshness';

/** How long ago something happened, or that it never did. */
export function When({ at }: { at: string | null }) {
  const { t, i18n } = useTranslation();
  if (!at) return <span className="muted">{t('settings.never')}</span>;
  // Always something past: a server clock a second ahead must not read as "in 1 second".
  const then = new Date(Math.min(new Date(at).getTime(), Date.now()));
  return <time dateTime={at}>{ago(then, new Date(), i18n.language)}</time>;
}
