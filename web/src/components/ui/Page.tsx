// SPDX-License-Identifier: AGPL-3.0-only
// The body of a screen (Yagra ADR-246). Which layout a screen takes is in Yagra's
// `ui-conventions.md`:
//   list      PageHeader + TableToolbar + DataTable; the table fills the height
//   sections  PageHeader + cards stacked 16px apart
// Census has only the list so far; the other layouts arrive with their first screen.

import type { ReactNode } from 'react';
import './Page.css';

export function Page({ layout, children }: { layout: 'list'; children: ReactNode }) {
  return <div className={`ui-page is-${layout}`}>{children}</div>;
}
