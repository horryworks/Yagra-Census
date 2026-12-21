// SPDX-License-Identifier: AGPL-3.0-only
// The left menu (ADR-023): the seal and word mark, the sections in their groups, and Settings after
// the menu, set apart by a rule (ADR-022). A section's link lands on its first part; the parts are
// the top row (`SectionTabs`).

import { useTranslation } from 'react-i18next';
import { Link, useLocation } from 'react-router-dom';
import { NAV, SETTINGS_ITEM, sectionForPath } from '../../nav';
import { settingsLanding } from '../../settingsNav';
import { useSession } from './sessionContext';
import { Logo } from './Logo';
import './Sidebar.css';

export function Sidebar() {
  const { t } = useTranslation();
  const { can } = useSession();
  const { pathname } = useLocation();
  // Every Settings page lights the one Settings link.
  const inSettings = pathname.startsWith('/settings');
  const current = sectionForPath(pathname)?.id;
  return (
    <nav className="sidebar" aria-label={t('shell.menu')}>
      <Link to="/" className="sidebar-home">
        <Logo />
        <span className="sidebar-suite">Yagra</span>
        <span className="sidebar-wordmark">{t('product')}</span>
      </Link>
      {NAV.map((g, i) => (
        <div className="sidebar-group" key={g.labelKey ?? `g${i}`}>
          {g.labelKey && <div className="sidebar-group-label">{t(g.labelKey)}</div>}
          {g.sections.map((s) => {
            const on = s.id === current;
            return (
              <Link
                key={s.id}
                to={s.items[0].path}
                className={`sidebar-link${on ? ' active' : ''}`}
                aria-current={on ? 'page' : undefined}
              >
                {t(s.labelKey)}
              </Link>
            );
          })}
        </div>
      ))}
      <div className="sidebar-foot">
        <Link
          to={settingsLanding(can)}
          className={`sidebar-link${inSettings ? ' active' : ''}`}
          aria-current={inSettings ? 'page' : undefined}
        >
          {t(SETTINGS_ITEM.labelKey)}
        </Link>
      </div>
    </nav>
  );
}
