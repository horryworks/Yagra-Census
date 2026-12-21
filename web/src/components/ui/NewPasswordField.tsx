// SPDX-License-Identifier: AGPL-3.0-only
// The field where a new password is typed (a new user, a reset, one's own change). The rule is
// the placeholder; once the field is left too short it says so in red, so a disabled submit
// button never has to be guessed at.

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Field } from './Form';

/** The server's minimum (`check_new_password`, error code `password_too_short`). */
export const MIN_PASSWORD = 12;

export function NewPasswordField({
  label,
  value,
  onChange,
  error,
}: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  /** An error from the server, shown in place of the length check. */
  error?: string | null;
}) {
  const { t } = useTranslation();
  const [left, setLeft] = useState(false);
  const short = left && value.length > 0 && value.length < MIN_PASSWORD;
  return (
    <Field label={label} error={error ?? (short ? t('errors.password_too_short') : null)}>
      <input
        className="field"
        type="password"
        autoComplete="new-password"
        placeholder={t('account.passwordRule')}
        value={value}
        onBlur={() => setLeft(true)}
        onChange={(e) => onChange(e.target.value)}
      />
    </Field>
  );
}
