// SPDX-License-Identifier: AGPL-3.0-only
// A row of tabs across a screen (Yagra's `Tabs`, cut to what Census uses): each tab a button,
// the current one underlined. The screen draws the current tab's content.

import './Tabs.css';

export interface TabSpec {
  key: string;
  label: string;
  /** A count beside the label; omitted when there is nothing to count. */
  count?: number;
}

export function Tabs({
  label,
  tabs,
  current,
  onSelect,
}: {
  label: string;
  tabs: TabSpec[];
  current: string;
  onSelect: (key: string) => void;
}) {
  return (
    <div className="ui-tabs" role="tablist" aria-label={label}>
      {tabs.map((tab) => (
        <button
          key={tab.key}
          type="button"
          role="tab"
          aria-selected={tab.key === current}
          className="ui-tab"
          onClick={() => onSelect(tab.key)}
        >
          {tab.label}
          {tab.count !== undefined && <span className="ui-tab-count">{tab.count}</span>}
        </button>
      ))}
    </div>
  );
}
