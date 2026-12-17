// SPDX-License-Identifier: AGPL-3.0-only
// Page header: a title, the one line under it, and a right-aligned actions slot.
//
// The line under the title is the screen's nav description (Yagra ADR-200), so the two cannot
// drift apart. A screen does not write a note of its own.

import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useLocation } from 'react-router-dom';
import { navItemForPath } from '../../nav';
import './PageHeader.css';

export function PageHeader({ title, actions }: { title: ReactNode; actions?: ReactNode }) {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const item = navItemForPath(pathname);
  return (
    <header className="pageheader">
      <div className="pageheader-row">
        <div>
          <h1 className="pageheader-title">{title}</h1>
          {item && <p className="pageheader-note">{t(item.descKey)}</p>}
        </div>
        {actions && <div className="pageheader-actions">{actions}</div>}
      </div>
    </header>
  );
}
