// SPDX-License-Identifier: AGPL-3.0-only
// The flat surface a section sits on (Yagra's `Card`): an optional title, a right-aligned actions
// slot, and a body that spaces what it holds.

import type { ReactNode } from 'react';
import './Card.css';

export function Card({
  title,
  actions,
  children,
}: {
  title?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="card">
      {(title || actions) && (
        <div className="card-head">
          {title && <h2 className="card-title">{title}</h2>}
          {actions && <div className="card-actions">{actions}</div>}
        </div>
      )}
      <div className="card-body">{children}</div>
    </section>
  );
}
