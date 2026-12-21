// SPDX-License-Identifier: AGPL-3.0-only
// The signed-in user's own menu at the right of the top bar (ADR-022, as in Yagra): their
// preferences, their password (local accounts), and signing out. Settings that change Census
// for everyone are under Settings, never here.

import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Field, Fields, FormError, FormFooter } from '../ui/Form';
import { Modal } from '../ui/Modal';
import { saveError } from '../../lib/ciForm';
import { ApiError, changePassword, type Preferences } from '../../services/api';
import { useSession } from './sessionContext';
import './AccountMenu.css';

export function AccountMenu() {
  const { t, i18n } = useTranslation();
  const { me, setPreferences, signOut } = useSession();
  const [open, setOpen] = useState(false);
  const [passwordOpen, setPasswordOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    document.addEventListener('mousedown', onDown);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('mousedown', onDown);
      document.removeEventListener('keydown', onKey);
    };
  }, [open]);

  const p = me.preferences;
  const set = (change: Preferences) => void setPreferences(change).catch(() => {});

  return (
    <div className="account" ref={box}>
      <button
        type="button"
        className="btn btn-ghost account-button"
        aria-expanded={open}
        aria-haspopup="true"
        onClick={() => setOpen((o) => !o)}
      >
        {me.display_name} ▾
      </button>
      {open && (
        <div className="account-menu" role="dialog" aria-label={t('account.label')}>
          <div className="account-who">
            <strong>{me.display_name}</strong>
            <span className="muted">
              {t(`roles.${me.role}`)}
              {me.email ? ` · ${me.email}` : ''}
            </span>
          </div>
          <div className="account-prefs">
            <Fields>
              <Field label={t('account.language')}>
                <select
                  className="field"
                  value={p.language ?? (i18n.language.startsWith('ja') ? 'ja' : 'en')}
                  onChange={(e) => set({ language: e.target.value as Preferences['language'] })}
                >
                  <option value="en">English</option>
                  <option value="ja">日本語</option>
                </select>
              </Field>
              <Field label={t('account.theme')}>
                <select
                  className="field"
                  value={p.theme ?? 'system'}
                  onChange={(e) => set({ theme: e.target.value as Preferences['theme'] })}
                >
                  {(['system', 'light', 'dark'] as const).map((v) => (
                    <option key={v} value={v}>
                      {t(`account.themes.${v}`)}
                    </option>
                  ))}
                </select>
              </Field>
              <Field label={t('account.placeNames')}>
                <select
                  className="field"
                  value={p.place_names ?? 'english'}
                  onChange={(e) =>
                    set({
                      place_names: e.target.value as Preferences['place_names'],
                    })
                  }
                >
                  <option value="english">{t('names.en')}</option>
                  <option value="local">{t('names.local')}</option>
                </select>
              </Field>
            </Fields>
          </div>
          <div className="account-actions">
            {me.auth_source === 'local' && (
              <button
                type="button"
                className="btn btn-outline"
                onClick={() => {
                  setOpen(false);
                  setPasswordOpen(true);
                }}
              >
                {t('account.changePassword')}
              </button>
            )}
            <button type="button" className="btn btn-outline" onClick={() => void signOut()}>
              {t('account.signOut')}
            </button>
          </div>
        </div>
      )}
      {passwordOpen && <PasswordModal onClose={() => setPasswordOpen(false)} />}
    </div>
  );
}

function PasswordModal({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation();
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<{
    current?: string;
    new?: string;
    form?: string;
  }>({});
  const ready = current !== '' && next.length >= 12;
  const submit = async () => {
    setBusy(true);
    setErrors({});
    try {
      await changePassword(current, next);
      onClose();
    } catch (e) {
      if (e instanceof ApiError && e.field === 'current')
        setErrors({ current: t('errors.wrong_password') });
      else if (e instanceof ApiError && e.field === 'new')
        setErrors({ new: t('account.passwordRule') });
      else setErrors({ form: saveError(e, t).message });
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('account.changePassword')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={ready}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={t('actions.save')}
        />
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (ready && !busy) void submit();
        }}
      >
        <Fields>
          <Field label={t('account.currentPassword')} error={errors.current}>
            <input
              className="field"
              type="password"
              autoComplete="current-password"
              value={current}
              onChange={(e) => setCurrent(e.target.value)}
            />
          </Field>
          <Field label={t('account.newPassword')} error={errors.new}>
            <input
              className="field"
              type="password"
              autoComplete="new-password"
              placeholder={t('account.passwordRule')}
              value={next}
              onChange={(e) => setNext(e.target.value)}
            />
          </Field>
          <FormError error={errors.form ?? null} />
        </Fields>
      </form>
    </Modal>
  );
}
