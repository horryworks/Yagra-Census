// SPDX-License-Identifier: AGPL-3.0-only
import { useTranslation } from 'react-i18next';
import { Link } from 'react-router-dom';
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
    </header>
  );
}
