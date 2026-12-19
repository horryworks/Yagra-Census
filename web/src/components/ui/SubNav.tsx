// SPDX-License-Identifier: AGPL-3.0-only
// A screen's own sub-menu down its left side: one detail page split into parts instead of
// everything at once (the mock's CI detail and Settings). The parts are buttons; the screen
// draws the one that is current.

import type { ReactNode } from 'react';
import './SubNav.css';

export interface SubNavItem {
  key: string;
  label: ReactNode;
  /** A count beside the label ("Services 4"); omitted when there is nothing to count. */
  count?: number;
}

export function SubNav({
  label,
  items,
  current,
  onSelect,
}: {
  /** What the menu is, for a screen reader. */
  label: string;
  items: SubNavItem[];
  current: string;
  onSelect: (key: string) => void;
}) {
  return (
    <nav className="subnav" aria-label={label}>
      {items.map((i) => (
        <button
          key={i.key}
          type="button"
          className="subnav-item"
          aria-current={i.key === current ? 'page' : undefined}
          onClick={() => onSelect(i.key)}
        >
          <span>{i.label}</span>
          {i.count !== undefined && <span className="subnav-count">{i.count}</span>}
        </button>
      ))}
    </nav>
  );
}

/** The sub-menu beside the part it shows. */
export function WithSubNav({ nav, children }: { nav: ReactNode; children: ReactNode }) {
  return (
    <div className="subnav-layout">
      {nav}
      <div className="subnav-body">{children}</div>
    </div>
  );
}
