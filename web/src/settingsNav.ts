// SPDX-License-Identifier: AGPL-3.0-only
// The pages of Settings (ADR-022), once, in their groups and order. The Settings sub-menu draws
// from here and `PageHeader` takes each page's one line from here (through `navItemForPath`).
// Only pages that exist are listed (ADR-011): Notifications, TLS certificate and Support bundle
// come later.

import type { Privilege } from './services/api';

export interface SettingsPage {
  part: string;
  path: string;
  labelKey: string;
  descKey: string;
  /** What a person needs to open the page at all. */
  read: Privilege;
}

export interface SettingsGroup {
  labelKey: string;
  pages: readonly SettingsPage[];
}

const page = (part: string, read: Privilege = 'read'): SettingsPage => ({
  part,
  path: `/settings/${part}`,
  labelKey: `settings.pages.${part}.label`,
  descKey: `settings.pages.${part}.desc`,
  read,
});

export const SETTINGS: readonly SettingsGroup[] = [
  {
    labelKey: 'settings.groups.system',
    pages: [
      page('health'),
      page('intake'),
      page('fields'),
      page('outbound'),
      page('export', 'manage_settings'),
      page('upgrade', 'manage_settings'),
      page('about'),
    ],
  },
  {
    labelKey: 'settings.groups.access',
    pages: [
      page('users', 'manage_access'),
      page('roles'),
      page('authentication', 'manage_access'),
      page('api-tokens', 'manage_access'),
      page('audit', 'read_audit'),
    ],
  },
];

export const SETTINGS_PAGES: readonly SettingsPage[] = SETTINGS.flatMap((g) => g.pages);

/** The pages a person with these privileges may open, in menu order. */
export function visiblePages(can: (p: Privilege) => boolean): SettingsPage[] {
  return SETTINGS_PAGES.filter((p) => can(p.read));
}

const LAST = 'census.settings.last';

/** Where the Settings link goes: the page opened last, if it is still open to this person. */
export function settingsLanding(can: (p: Privilege) => boolean): string {
  const pages = visiblePages(can);
  let last: string | null = null;
  try {
    last = window.localStorage.getItem(LAST);
  } catch {
    // Private mode: start at the first page.
  }
  return (pages.find((p) => p.part === last) ?? pages[0] ?? SETTINGS_PAGES[0]).path;
}

export function rememberSettingsPage(part: string): void {
  try {
    window.localStorage.setItem(LAST, part);
  } catch {
    // Private mode: nothing to remember with.
  }
}
