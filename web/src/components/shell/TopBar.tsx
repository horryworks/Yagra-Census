// SPDX-License-Identifier: AGPL-3.0-only
// The band above every screen: one search box, and the signed-in user's own menu. The search
// finds configuration items by name and opens the list with the result.

import { useState, type FormEvent } from 'react';
import { useTranslation } from 'react-i18next';
import { useNavigate } from 'react-router-dom';
import { AccountMenu } from './AccountMenu';
import './TopBar.css';

export function TopBar() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [q, setQ] = useState('');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const term = q.trim();
    navigate(term ? `/cis?q=${encodeURIComponent(term)}` : '/cis');
  };
  return (
    <header className="topbar">
      <form role="search" className="topbar-search" onSubmit={submit}>
        <input
          className="field"
          type="search"
          aria-label={t('shell.search')}
          placeholder={t('shell.searchPlaceholder')}
          value={q}
          onChange={(e) => setQ(e.target.value)}
        />
      </form>
      <AccountMenu />
    </header>
  );
}
