// SPDX-License-Identifier: AGPL-3.0-only
// The screens, once. The top bar draws its links from here, and `PageHeader` takes the line under
// a screen's title from the same entry, so the two cannot drift (Yagra ADR-200).

export interface NavItem {
  path: string;
  labelKey: string;
  descKey: string;
}

export const NAV: readonly NavItem[] = [
  { path: '/', labelKey: 'nav.home', descKey: 'home.subtitle' },
  { path: '/cis', labelKey: 'nav.cis', descKey: 'nav.cisDesc' },
];

/** The screen the nav names at exactly this path. A drill-down under it (`/cis/<id>`) is not
 *  that screen, and takes no description from it. */
export function navItemForPath(pathname: string): NavItem | undefined {
  const path = pathname.length > 1 ? pathname.replace(/\/+$/, '') : pathname;
  return NAV.find((n) => n.path === path);
}
