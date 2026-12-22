// SPDX-License-Identifier: AGPL-3.0-only
// The menu, once (ADR-023): sections on the left, in groups; the parts of the open section in a
// row along the top. A section with one part shows no top row. The sidebar and the top row draw
// from here, and `PageHeader` takes the line under a screen's title from the same entry, so the
// three cannot drift (Yagra ADR-200).
//
// Every screen of the mock is listed, those whose data has no way in yet included: they say they
// are empty (ADR-023 decision 9, which set aside ADR-011's "only screens that exist").

import { SETTINGS_PAGES } from './settingsNav';

export interface NavItem {
  path: string;
  labelKey: string;
  descKey: string;
}

export interface NavSection {
  id: string;
  labelKey: string;
  /** The parts, in the top row's order; the first is where the left link lands. */
  items: readonly NavItem[];
}

export interface NavGroup {
  /** No label: the sections stand alone (Overview). */
  labelKey: string | null;
  sections: readonly NavSection[];
}

const item = (path: string, key: string): NavItem => ({
  path,
  labelKey: `nav.items.${key}`,
  descKey: `nav.items.${key}Desc`,
});

const section = (id: string, items: NavItem[]): NavSection => ({
  id,
  labelKey: `nav.sections.${id}`,
  items,
});

export const NAV: readonly NavGroup[] = [
  { labelKey: null, sections: [section('home', [item('/', 'home')])] },
  {
    labelKey: 'nav.groups.inventory',
    sections: [
      section('devices', [
        item('/devices/network', 'networkDevices'),
        item('/devices/stacks', 'stacks'),
        item('/devices/servers', 'servers'),
        item('/devices/vms', 'vms'),
        item('/devices/pcs', 'pcs'),
      ]),
      section('cloud', [
        item('/cloud/aws', 'aws'),
        item('/cloud/gcp', 'gcp'),
        item('/cloud/azure', 'azure'),
        item('/cloud/huawei', 'huawei'),
      ]),
      section('sites', [item('/sites', 'sites')]),
      section('ipam', [
        item('/ipam/prefixes', 'prefixes'),
        item('/ipam/addresses', 'addresses'),
        item('/ipam/vlans', 'vlans'),
      ]),
      section('circuits', [item('/circuits', 'circuits')]),
      section('certificates', [
        item('/certificates', 'certificates'),
        item('/certificates/domains', 'domains'),
        item('/certificates/hostnames', 'hostnames'),
      ]),
    ],
  },
  {
    labelKey: 'nav.groups.business',
    sections: [
      section('services', [item('/services', 'services')]),
      section('contracts', [
        item('/contracts', 'contracts'),
        item('/contracts/licences', 'licences'),
        item('/contracts/costs', 'costs'),
      ]),
      section('organisation', [item('/teams', 'teams'), item('/people', 'people'), item('/vendors', 'vendors')]),
    ],
  },
  {
    labelKey: 'nav.groups.operations',
    sections: [
      section('review', [
        item('/review', 'queue'),
        item('/review/unclassified', 'unclassified'),
        item('/review/retire', 'retire'),
      ]),
      section('renewals', [item('/renewals', 'renewals')]),
    ],
  },
  { labelKey: 'nav.groups.intake', sections: [section('sources', [item('/sources', 'sources')])] },
];

export const SECTIONS: readonly NavSection[] = NAV.flatMap((g) => g.sections);

/** The settings link at the foot of the menu (ADR-022); its pages are in `settingsNav.ts`. */
export const SETTINGS_ITEM: NavItem = {
  path: '/settings',
  labelKey: 'nav.settings',
  descKey: 'nav.settingsDesc',
};

const ALL: readonly NavItem[] = [
  ...SECTIONS.flatMap((s) => s.items),
  ...SETTINGS_PAGES.map((p) => ({ path: p.path, labelKey: p.labelKey, descKey: p.descKey })),
];

function trim(pathname: string): string {
  return pathname.length > 1 ? pathname.replace(/\/+$/, '') : pathname;
}

/** The screen the nav names at exactly this path. A drill-down under it (`/contracts/<id>`) is
 *  not that screen, and takes no description from it. */
export function navItemForPath(pathname: string): NavItem | undefined {
  const path = trim(pathname);
  return ALL.find((n) => n.path === path);
}

/** The section a path belongs to: the one with a part at this path, else the one with a part this
 *  path drills down from (`/contracts/<id>` is in Contracts). Overview owns `/` alone. */
export function sectionForPath(pathname: string): NavSection | undefined {
  const path = trim(pathname);
  const exact = SECTIONS.find((s) => s.items.some((i) => i.path === path));
  if (exact) return exact;
  return SECTIONS.find((s) => s.items.some((i) => i.path !== '/' && path.startsWith(`${i.path}/`)));
}

/** The list of a CI kind: where a drill-down into one CI goes back to (ADR-023). */
export const KIND_LIST: Record<string, string> = {
  network_device: '/devices/network',
  device_stack: '/devices/stacks',
  server: '/devices/servers',
  vm: '/devices/vms',
  pc: '/devices/pcs',
  cloud_resource: '/cloud/aws',
  circuit: '/circuits',
  certificate: '/certificates',
  domain: '/certificates/domains',
  hostname: '/certificates/hostnames',
};
