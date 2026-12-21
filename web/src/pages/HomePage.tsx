// SPDX-License-Identifier: AGPL-3.0-only
// Overview: the figures that say whether the ledger is in shape, each a way into its screen, and
// whether the server and its database answer.

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
import { Card } from '../components/ui/Card';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';
import { KIND_LIST } from '../nav';
import { coveragePercent } from '../lib/overview';
import { getAbout, getOverview, isReady, type Overview } from '../services/api';
import './HomePage.css';

type ServerState =
  | { kind: 'checking' }
  | { kind: 'connected'; version: string }
  | { kind: 'dbDown'; version: string }
  | { kind: 'unreachable' };

export function HomePage() {
  const { t } = useTranslation();
  const [server, setServer] = useState<ServerState>({ kind: 'checking' });
  const [ov, setOv] = useState<Overview | null>(null);

  useEffect(() => {
    let live = true;
    (async () => {
      try {
        const about = await getAbout();
        const ready = await isReady().catch(() => false);
        if (live) setServer({ kind: ready ? 'connected' : 'dbDown', version: about.version });
        if (ready) {
          const o = await getOverview();
          if (live) setOv(o);
        }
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
  const max = Math.max(1, ...(ov?.kinds.map((k) => k.count) ?? [0]));

  return (
    <Page layout="sections">
      <PageHeader title={t('nav.home')} />
      {ov && (
        <>
          <div className="home-kpis">
            <Kpi
              label={t('home.coverage')}
              value={coveragePercent(ov.coverage)}
              sub={t('home.coverageOf', {
                count: ov.coverage.devices,
                with: ov.coverage.with_owner_and_service,
              })}
              link={t('home.coverageLink')}
              to="/cis"
            />
            <Kpi
              label={t('nav.review')}
              value={String(ov.review_open)}
              link={t('home.reviewLink')}
              to="/review"
            />
            <Kpi
              label={t('nav.sources')}
              value={String(ov.sources)}
              link={t('home.sourcesLink')}
              to="/sources"
            />
          </div>
          <Card title={t('home.byKind')}>
            {ov.kinds.length === 0 ? (
              <p className="muted">{t('cis.empty')}</p>
            ) : (
              <div className="home-bars">
                {ov.kinds.map((k) => (
                  <Link key={k.kind} to={KIND_LIST[k.kind] ?? '/cis'} className="home-bar">
                    <span className="home-bar-label">{t(`kinds.${k.kind}`)}</span>
                    <span className="home-bar-track">
                      <span
                        className="home-bar-fill"
                        style={{ width: `${Math.max(2, (k.count / max) * 100)}%` }}
                      />
                    </span>
                    <span className="home-bar-count">{k.count}</span>
                  </Link>
                ))}
              </div>
            )}
          </Card>
        </>
      )}
      <p className={`home-status home-status--${server.kind}`} role="status">
        {line}
      </p>
    </Page>
  );
}

function Kpi({
  label,
  value,
  sub,
  link,
  to,
}: {
  label: string;
  value: string;
  sub?: string;
  link: string;
  to: string;
}) {
  return (
    <section className="home-kpi">
      <div className="home-kpi-label">{label}</div>
      <div className="home-kpi-value">{value}</div>
      {sub && <div className="home-kpi-label">{sub}</div>}
      <Link to={to} className="home-kpi-link">
        {link}
      </Link>
    </section>
  );
}
