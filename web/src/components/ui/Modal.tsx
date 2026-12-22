// SPDX-License-Identifier: AGPL-3.0-only
// A dialog: a title, a body, a footer of buttons (Yagra's `Modal`, cut to what Census uses).
//
// Kept from Yagra:
//  - The backdrop closes the dialog only when a press both STARTS and ENDS on it. A text selection
//    in a field released past the dialog's edge is a click on the overlay, and closing then threw
//    away what was typed.
//  - Escape closes it; focus moves into it on open and back to the opener on close.
//  - It owns its fields: the page mounts it conditionally, and closing is the reset.

import { useEffect, useId, useRef, type ReactNode } from 'react';
import { isComposing } from '../../lib/ime';
import './Modal.css';

export function Modal({
  title,
  onClose,
  footer,
  children,
}: {
  title: ReactNode;
  onClose: () => void;
  footer: ReactNode;
  children: ReactNode;
}) {
  const titleId = useId();
  const box = useRef<HTMLDivElement>(null);
  const pressedOnOverlay = useRef(false);
  const close = useRef(onClose);
  close.current = onClose;

  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    const first = box.current?.querySelector<HTMLElement>('input, select, textarea, button');
    first?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isComposing(e)) close.current();
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
      opener?.focus();
    };
  }, []);

  return (
    <div
      className="modal-overlay"
      onMouseDown={(e) => {
        pressedOnOverlay.current = e.target === e.currentTarget;
      }}
      onClick={(e) => {
        if (pressedOnOverlay.current && e.target === e.currentTarget) onClose();
        pressedOnOverlay.current = false;
      }}
    >
      <div className="modal" role="dialog" aria-modal="true" aria-labelledby={titleId} ref={box}>
        <div className="modal-head">
          <h2 id={titleId} className="modal-title">
            {title}
          </h2>
        </div>
        <div className="modal-body">{children}</div>
        <div className="modal-footer">{footer}</div>
      </div>
    </div>
  );
}
