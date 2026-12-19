// SPDX-License-Identifier: AGPL-3.0-only
// A short label in a pill: a kind, a lifecycle, a state. Yagra's badge look, neutral by default.

import type { ReactNode } from 'react';
import './Chip.css';

export function Chip({ children }: { children: ReactNode }) {
  return <span className="chip">{children}</span>;
}

/** Chips in a row, wrapping. */
export function ChipRow({ children }: { children: ReactNode }) {
  return <div className="chip-row">{children}</div>;
}
