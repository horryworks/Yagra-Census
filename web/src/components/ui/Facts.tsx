// SPDX-License-Identifier: AGPL-3.0-only
// "Name: value" read-only facts (Yagra's `Facts`, rows layout only): one column of labels, one of
// values, lined up across every row.

import type { ReactNode } from 'react';
import './Facts.css';

export interface Fact {
  key: string;
  label: ReactNode;
  value: ReactNode;
}

export function Facts({ items }: { items: Fact[] }) {
  return (
    <dl className="ui-facts is-rows">
      {items.map((f) => (
        <div className="ui-fact" key={f.key}>
          <dt>{f.label}</dt>
          <dd>{f.value}</dd>
        </div>
      ))}
    </dl>
  );
}
