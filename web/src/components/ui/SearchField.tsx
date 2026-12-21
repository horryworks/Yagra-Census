// SPDX-License-Identifier: AGPL-3.0-only
// The one search box (Yagra's `SearchField`, ADR-132 there): a controlled text entry that can empty
// itself. While it holds anything, a ✕ at its right edge clears it.
//
// The ✕ prevents default on `mousedown` and acts on `click`: a popover that dismisses on mousedown
// would otherwise be gone before the click arrives. `type="search"` with the browser's own ✕ hidden
// in CSS, so every browser shows the one drawn here.

import type { InputHTMLAttributes, Ref } from 'react';
import { useTranslation } from 'react-i18next';
import './SearchField.css';

type Props = Omit<InputHTMLAttributes<HTMLInputElement>, 'type' | 'value'> & {
  value: string;
  onClear: () => void;
  /** A leading magnifier, and the 240px standalone width with it. */
  icon?: boolean;
  inputRef?: Ref<HTMLInputElement>;
};

export function SearchField({ value, onClear, icon = false, inputRef, className, ...rest }: Props) {
  const { t } = useTranslation();
  return (
    <div className={icon ? 'sfield sfield-icon' : 'sfield'}>
      {icon && (
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
          <circle cx="11" cy="11" r="7" />
          <path d="M20 20l-3.5-3.5" />
        </svg>
      )}
      <input
        ref={inputRef}
        type="search"
        className={['sfield-input', className].filter(Boolean).join(' ')}
        value={value}
        {...rest}
      />
      {value !== '' && (
        <button
          type="button"
          className="sfield-clear"
          tabIndex={-1}
          aria-label={t('filter.clearSearch')}
          onMouseDown={(e) => e.preventDefault()}
          onClick={onClear}
        >
          ✕
        </button>
      )}
    </div>
  );
}
