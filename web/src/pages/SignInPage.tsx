// SPDX-License-Identifier: AGPL-3.0-only
// Signing in (ADR-022): the organisation's sign-in (SSO) when it is set up, a local password
// otherwise or as well. The SSO round trip comes back to /sign-in/callback.

import { useEffect, useRef, useState, type FormEvent } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '../components/ui/Button';
import { Field, Fields, FormError } from '../components/ui/Form';
import { Logo } from '../components/shell/Logo';
import {
  ApiError,
  beginSso,
  completeSso,
  takeSsoState,
  getSignInOptions,
  signIn,
  type SignInOptions,
} from '../services/api';
import './SignInPage.css';

function Brand() {
  const { t } = useTranslation();
  return (
    <div className="signin-brand">
      <Logo />
      <span className="sidebar-suite">Yagra</span>
      <span className="sidebar-wordmark">{t('product')}</span>
    </div>
  );
}

function errorText(e: unknown, t: (k: string) => string): string {
  if (e instanceof ApiError) {
    if (e.status === 401) return t('signin.refused');
    if (e.status === 429) return t('signin.tooMany');
    if (e.status === 502) return t('signin.idpDown');
  }
  return t('errors.unreachable');
}

export function SignInPage({ onSignedIn }: { onSignedIn: () => void }) {
  const { t } = useTranslation();
  const [options, setOptions] = useState<SignInOptions | null>(null);
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    getSignInOptions()
      .then(setOptions)
      .catch(() => setOptions({ local: true, sso: false }));
  }, []);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!username.trim() || !password) return;
    setBusy(true);
    setError(null);
    try {
      await signIn(username.trim(), password);
      onSignedIn();
    } catch (err) {
      setError(errorText(err, t));
      setBusy(false);
    }
  };

  const sso = async () => {
    setBusy(true);
    setError(null);
    try {
      window.location.assign(await beginSso());
    } catch (err) {
      setError(errorText(err, t));
      setBusy(false);
    }
  };

  return (
    <main className="signin">
      <div className="signin-box">
        <Brand />
        <h1 className="sr-only">{t('signin.title')}</h1>
        {options?.sso && (
          <>
            <Button type="button" variant="primary" disabled={busy} onClick={() => void sso()}>
              {t('signin.sso')}
            </Button>
            <div className="signin-or">{t('signin.or')}</div>
          </>
        )}
        <form onSubmit={(e) => void submit(e)}>
          <Fields>
            <Field label={t('signin.username')}>
              <input
                className="field"
                autoComplete="username"
                autoFocus
                value={username}
                onChange={(e) => setUsername(e.target.value)}
              />
            </Field>
            <Field label={t('signin.password')}>
              <input
                className="field"
                type="password"
                autoComplete="current-password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </Field>
            <FormError error={error} />
            <Button
              type="submit"
              variant={options?.sso ? 'outline' : 'primary'}
              disabled={busy || !username.trim() || !password}
            >
              {t('signin.submit')}
            </Button>
          </Fields>
        </form>
      </div>
    </main>
  );
}

/** Where the IdP sends the browser back: finishes the sign-in, then opens the app. */
export function SsoCallbackPage({ onSignedIn }: { onSignedIn: () => void }) {
  const { t } = useTranslation();
  const [error, setError] = useState<string | null>(null);
  // A code and its state are good for one exchange: never run twice (StrictMode re-runs effects).
  const started = useRef(false);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    const q = new URLSearchParams(window.location.search);
    const code = q.get('code');
    const state = q.get('state');
    if (!code || !state || !takeSsoState(state)) {
      setError(t('signin.refused'));
      return;
    }
    completeSso(code, state)
      .then(() => {
        window.history.replaceState(null, '', '/');
        onSignedIn();
      })
      .catch((e: unknown) => setError(errorText(e, t)));
  }, [onSignedIn, t]);
  return (
    <main className="signin">
      <div className="signin-box">
        <Brand />
        {error ? (
          <>
            <FormError error={error} />
            <a href="/">{t('signin.again')}</a>
          </>
        ) : (
          <p className="signin-or">{t('signin.finishing')}</p>
        )}
      </div>
    </main>
  );
}
