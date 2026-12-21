// SPDX-License-Identifier: AGPL-3.0-only
// The left menu (the mock's shell): the seal and word mark, the screens in their groups, and
// Settings after the menu, set apart by a rule (ADR-022).

import { useTranslation } from 'react-i18next';
import { Link, NavLink, useLocation } from 'react-router-dom';
import { NAV, SETTINGS_ITEM } from '../../nav';
import { settingsLanding } from '../../settingsNav';
import { useSession } from './sessionContext';
import { Logo } from './Logo';
import './Sidebar.css';

export function Sidebar() {
  const { t } = useTranslation();
  const { can } = useSession();
  // Every Settings page lights the one Settings link.
  const inSettings = useLocation().pathname.startsWith('/settings');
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
          {g.items.map((n) => (
            <NavLink key={n.path} to={n.path} end={n.path === '/'} className="sidebar-link">
              {t(n.labelKey)}
            </NavLink>
          ))}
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
