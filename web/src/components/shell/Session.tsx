// SPDX-License-Identifier: AGPL-3.0-only
// The signed-in user (ADR-022): who it is, what they may do, and their preferences.
//
// - `SessionGate` reads `GET /session` once. Without a session it draws the sign-in screen (or
//   finishes an SSO sign-in at /sign-in/callback); with one, the app.
// - `useCan(privilege)` is how a screen decides whether to draw a control. It reads the
//   server's answer; the WebUI keeps no copy of the role table (Yagra ADR-056).
// - Preferences (language, theme, place names) are applied here and saved with the user.

import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { onNameModeChange, setNameMode } from '../../lib/nameMode';
import { SessionContext, type SessionValue } from './sessionContext';
import {
  getMe,
  getToken,
  savePreferences,
  setOnUnauthorized,
  signOut,
  type Me,
  type Preferences,
} from '../../services/api';

/** Light or dark, from the preference or (by default) the OS. */
function useTheme(theme: Preferences['theme']) {
  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const apply = () => {
      const dark = theme === 'dark' || (theme !== 'light' && mq.matches);
      document.documentElement.dataset.theme = dark ? 'dark' : 'light';
    };
    apply();
    mq.addEventListener('change', apply);
    return () => mq.removeEventListener('change', apply);
  }, [theme]);
}

type State = { kind: 'loading' } | { kind: 'signed-out' } | { kind: 'signed-in'; me: Me };

export function SessionGate({
  signedOut,
  children,
}: {
  /** What to draw without a session: the sign-in screen, given what to do once signed in. */
  signedOut: (onSignedIn: () => void) => ReactNode;
  children: ReactNode;
}) {
  const { i18n } = useTranslation();
  const [state, setState] = useState<State>(() =>
    getToken() ? { kind: 'loading' } : { kind: 'signed-out' },
  );
  const load = useCallback(() => {
    if (!getToken()) {
      setState({ kind: 'signed-out' });
      return;
    }
    setState({ kind: 'loading' });
    getMe()
      .then((me) => setState({ kind: 'signed-in', me }))
      .catch(() => setState({ kind: 'signed-out' }));
  }, []);

  useEffect(() => {
    setOnUnauthorized(() => setState({ kind: 'signed-out' }));
    load();
  }, [load]);

  const prefs = state.kind === 'signed-in' ? state.me.preferences : {};
  useTheme(prefs.theme);
  useEffect(() => {
    if (prefs.language && prefs.language !== i18n.language)
      void i18n.changeLanguage(prefs.language);
  }, [prefs.language, i18n]);
  useEffect(() => {
    if (prefs.place_names) setNameMode(prefs.place_names === 'local' ? 'local' : 'en');
  }, [prefs.place_names]);

  const setPreferences = useCallback(async (p: Preferences) => {
    const saved = await savePreferences(p);
    setState((s) => (s.kind === 'signed-in' ? { ...s, me: { ...s.me, preferences: saved } } : s));
  }, []);

  // A place-name choice made on the Sites tree is kept with the user too.
  const signedIn = state.kind === 'signed-in';
  const storedNames = prefs.place_names;
  useEffect(() => {
    if (!signedIn) return;
    return onNameModeChange((mode) => {
      const want = mode === 'local' ? 'local' : 'english';
      if (want !== storedNames) void setPreferences({ place_names: want }).catch(() => {});
    });
  }, [signedIn, storedNames, setPreferences]);

  if (state.kind === 'loading') return null;
  if (state.kind === 'signed-out') return <>{signedOut(load)}</>;
  const value: SessionValue = {
    me: state.me,
    can: (p) => state.me.privileges.includes(p),
    setPreferences,
    signOut: async () => {
      await signOut().catch(() => {});
      setState({ kind: 'signed-out' });
    },
  };
  return <SessionContext.Provider value={value}>{children}</SessionContext.Provider>;
}
