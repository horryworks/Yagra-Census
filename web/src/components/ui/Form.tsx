// SPDX-License-Identifier: AGPL-3.0-only
// A dialog's form parts (Yagra's `FormLayout`, `Field` and `FormFooter`, cut to what Census uses).
//
//  - `Fields` stacks the fields with one gap, so no dialog spaces its own.
//  - `Field` is a label, its control, and the control's error line. The label is tied to the
//    control by id, so pressing it focuses the control. An optional `action` (a link) sits at the
//    end of the label's row: where to go when the control has nothing to offer.
//  - `FormFooter` is Cancel and the submit button: Cancel is disabled while the request is in
//    flight, the submit while busy or not ready.
//  - `FormError` is the error line after the fields, announced so a screen reader hears it.

import { cloneElement, useId, type ReactElement, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from './Button';
import './Form.css';

export function Fields({ children }: { children: ReactNode }) {
  return <div className="ui-fields">{children}</div>;
}

export function Field({
  label,
  error,
  action,
  unit,
  children,
}: {
  label: ReactNode;
  error?: string | null;
  action?: ReactNode;
  /** A unit after the control ("hours"). */
  unit?: string;
  /** One control; it is given the id the label points at. */
  children: ReactElement<{ id?: string; 'aria-invalid'?: boolean }>;
}) {
  const id = useId();
  return (
    <div className="ui-field">
      <div className="ui-field-head">
        <label className="ui-field-label" htmlFor={id}>
          {label}
        </label>
        {action && <span className="ui-field-action">{action}</span>}
      </div>
      {unit ? (
        <div className="ui-field-with-unit">
          {cloneElement(children, { id, 'aria-invalid': error ? true : undefined })}
          <span className="ui-field-unit">{unit}</span>
        </div>
      ) : (
        cloneElement(children, { id, 'aria-invalid': error ? true : undefined })
      )}
      {error && <p className="field-error">{error}</p>}
    </div>
  );
}

export function FormFooter({
  busy,
  canSubmit = true,
  onClose,
  onSubmit,
  submitLabel,
  variant = 'primary',
}: {
  busy: boolean;
  canSubmit?: boolean;
  onClose: () => void;
  onSubmit: () => void;
  submitLabel: ReactNode;
  /** `danger` for a submit that removes something. */
  variant?: 'primary' | 'danger';
}) {
  const { t } = useTranslation();
  return (
    <>
      <Button type="button" onClick={onClose} disabled={busy}>
        {t('actions.cancel')}
      </Button>
      <Button type="button" variant={variant} onClick={onSubmit} disabled={busy || !canSubmit}>
        {submitLabel}
      </Button>
    </>
  );
}

export function FormError({ error }: { error: string | null }) {
  if (!error) return null;
  return (
    <p className="form-error" role="alert">
      {error}
    </p>
  );
}
