// SPDX-License-Identifier: AGPL-3.0-only
// How a settings page reads what it shows.

import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '../../components/ui/Button';
import { EmptyState } from '../../components/ui/EmptyState';

/** Loads once (and again on `reload`), with a retry line when the server does not answer. */
export function useLoad<T>(load: () => Promise<T>): [T | null, () => void, ReactNode] {
  const { t } = useTranslation();
  const [value, setValue] = useState<T | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let live = true;
    setFailed(false);
    load()
      .then((v) => live && setValue(v))
      .catch(() => live && setFailed(true));
    return () => {
      live = false;
    };
    // `load` is a stable call to the API; reloading is what `attempt` is for.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attempt]);
  const reload = useCallback(() => setAttempt((a) => a + 1), []);
  const problem = failed ? (
    <EmptyState
      text={t('errors.unreachable')}
      action={
        <Button type="button" onClick={reload}>
          {t('actions.retry')}
        </Button>
      }
    />
  ) : null;
  return [value, reload, problem];
}
