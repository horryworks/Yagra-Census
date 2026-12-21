// SPDX-License-Identifier: AGPL-3.0-only
// The top row (ADR-023): the parts of the open section, as underlined tabs under the top bar. A
// section with one part draws nothing. Switches inside a screen (a service tier, a renewal window)
// stay `Segmented` buttons, so they never look like this row.

import { useTranslation } from 'react-i18next';
import { NavLink, useLocation } from 'react-router-dom';
import { sectionForPath } from '../../nav';
import './SectionTabs.css';

export function SectionTabs() {
  const { t } = useTranslation();
  const section = sectionForPath(useLocation().pathname);
  if (!section || section.items.length < 2) return null;
  return (
    <nav className="section-tabs" aria-label={t(section.labelKey)}>
      {section.items.map((i) => (
        <NavLink key={i.path} to={i.path} end className="section-tab">
          {t(i.labelKey)}
        </NavLink>
      ))}
    </nav>
  );
}
