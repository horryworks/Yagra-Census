// SPDX-License-Identifier: AGPL-3.0-only
// The action row above a list, left to right: a scope picker, a spacer, the result count, the
// primary action (Yagra's `TableToolbar`). Styles live in `styles/table.css`.

import type { ReactNode } from 'react';

export function TableToolbar({ children }: { children: ReactNode }) {
  return <div className="table-toolbar">{children}</div>;
}

/** Pushes the count and the action to the right. */
export function TableSpacer() {
  return <div className="table-spacer" />;
}

/** "N <noun>", with N emphasized. `text` is already localized with the count in it. */
export function ResultCount({ text }: { text: ReactNode }) {
  return <span className="table-count">{text}</span>;
}
