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

/** The screen a path belongs to: an exact match, else the longest prefix that is not the root. */
export function navItemForPath(pathname: string): NavItem | undefined {
  const exact = NAV.find((n) => n.path === pathname);
  if (exact) return exact;
  return NAV.filter((n) => n.path !== '/' && pathname.startsWith(`${n.path}/`)).sort(
    (a, b) => b.path.length - a.path.length,
  )[0];
}
