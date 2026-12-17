// SPDX-License-Identifier: AGPL-3.0-only
import { useTranslation } from 'react-i18next';
import { Link, NavLink } from 'react-router-dom';
import { NAV } from '../../nav';
import { Logo } from './Logo';
import './TopBar.css';

export function TopBar() {
  const { t } = useTranslation();
  return (
    <header className="topbar">
      <Link to="/" className="topbar-home">
        <Logo />
        <span className="topbar-suite">Yagra</span>
        <span className="topbar-wordmark">{t('product')}</span>
      </Link>
      <nav className="topbar-nav">
        {NAV.map((n) => (
          <NavLink key={n.path} to={n.path} end={n.path === '/'} className="topbar-link">
            {t(n.labelKey)}
          </NavLink>
        ))}
      </nav>
    </header>
  );
}
