// SPDX-License-Identifier: AGPL-3.0-only
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { getAbout, isReady } from '../services/api';
import './HomePage.css';

type ServerState =
  | { kind: 'checking' }
  | { kind: 'connected'; version: string }
  | { kind: 'dbDown'; version: string }
  | { kind: 'unreachable' };

export function HomePage() {
  const { t } = useTranslation();
  const [server, setServer] = useState<ServerState>({ kind: 'checking' });

  useEffect(() => {
    let live = true;
    (async () => {
      try {
        const about = await getAbout();
        const ready = await isReady().catch(() => false);
        if (live) setServer({ kind: ready ? 'connected' : 'dbDown', version: about.version });
      } catch {
        if (live) setServer({ kind: 'unreachable' });
      }
    })();
    return () => {
      live = false;
    };
  }, []);

  const line =
    server.kind === 'checking' || server.kind === 'unreachable'
      ? t(`status.${server.kind}`)
      : t(`status.${server.kind}`, { version: server.version });

  return (
    <section>
      <h1 className="home-title">{t('home.title')}</h1>
      <p className="home-subtitle">{t('home.subtitle')}</p>
      <p className={`home-status home-status--${server.kind}`} role="status">
        {line}
      </p>
    </section>
  );
}
