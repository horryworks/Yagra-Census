// SPDX-License-Identifier: AGPL-3.0-only
// The left menu (the mock's shell): the seal and word mark, then the screens in their groups.

import { useTranslation } from 'react-i18next';
import { Link, NavLink } from 'react-router-dom';
import { NAV } from '../../nav';
import { Logo } from './Logo';
import './Sidebar.css';

export function Sidebar() {
  const { t } = useTranslation();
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
    </nav>
  );
}
