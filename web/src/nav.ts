// SPDX-License-Identifier: AGPL-3.0-only
// The screens, once, in the left menu's groups. The sidebar draws its links from here, and
// `PageHeader` takes the line under a screen's title from the same entry, so the two cannot
// drift (Yagra ADR-200). Only screens that exist are listed (ADR-011).

import { SETTINGS_PAGES } from './settingsNav';

export interface NavItem {
  path: string;
  labelKey: string;
  descKey: string;
}

export interface NavGroup {
  /** No label: the items stand alone (Overview). */
  labelKey: string | null;
  items: readonly NavItem[];
}

export const NAV: readonly NavGroup[] = [
  { labelKey: null, items: [{ path: '/', labelKey: 'nav.home', descKey: 'home.subtitle' }] },
  {
    labelKey: 'nav.groups.ledger',
    items: [
      { path: '/cis', labelKey: 'nav.cis', descKey: 'nav.cisDesc' },
      { path: '/services', labelKey: 'nav.services', descKey: 'nav.servicesDesc' },
      { path: '/sites', labelKey: 'nav.places', descKey: 'nav.placesDesc' },
      { path: '/network', labelKey: 'nav.network', descKey: 'nav.networkDesc' },
      { path: '/contracts', labelKey: 'nav.contracts', descKey: 'nav.contractsDesc' },
      { path: '/teams', labelKey: 'nav.teams', descKey: 'nav.teamsDesc' },
      { path: '/people', labelKey: 'nav.people', descKey: 'nav.peopleDesc' },
      { path: '/vendors', labelKey: 'nav.vendors', descKey: 'nav.vendorsDesc' },
    ],
  },
  {
    labelKey: 'nav.groups.operations',
    items: [
      { path: '/review', labelKey: 'nav.review', descKey: 'nav.reviewDesc' },
      { path: '/renewals', labelKey: 'nav.renewals', descKey: 'nav.renewalsDesc' },
    ],
  },
  {
    labelKey: 'nav.groups.intake',
    items: [{ path: '/sources', labelKey: 'nav.sources', descKey: 'nav.sourcesDesc' }],
  },
];

/** The settings link at the foot of the menu (ADR-022); its pages are in `settingsNav.ts`. */
export const SETTINGS_ITEM: NavItem = {
  path: '/settings',
  labelKey: 'nav.settings',
  descKey: 'nav.settingsDesc',
};

const ALL: readonly NavItem[] = [
  ...NAV.flatMap((g) => g.items),
  ...SETTINGS_PAGES.map((p) => ({ path: p.path, labelKey: p.labelKey, descKey: p.descKey })),
];

/** The screen the nav names at exactly this path. A drill-down under it (`/cis/<id>`) is not
 *  that screen, and takes no description from it. */
export function navItemForPath(pathname: string): NavItem | undefined {
  const path = pathname.length > 1 ? pathname.replace(/\/+$/, '') : pathname;
  return ALL.find((n) => n.path === path);
}
