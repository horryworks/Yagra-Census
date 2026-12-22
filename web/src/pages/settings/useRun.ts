// SPDX-License-Identifier: AGPL-3.0-only
// Follows an upgrade's run (ADR-025) from the Upgrade page.

import { useEffect, useRef, useState } from 'react';
import { GIVE_UP_MS, whatHappened, type Reach } from '../../lib/upgradeRun';
import { getUpgrade, type UpgradePlan, type UpgradeRun, type UpgradeState } from '../../services/api';

const POLL_MS = 2000;

/** Reads the page again while a run is going. Census itself goes away in the middle of a move, so
 *  a read that fails is part of it, until it has lasted longer than the updater waits. */
export function useRun(
  u: UpgradeState | null,
  onState: (u: UpgradeState) => void,
  onPlanned: (p: UpgradePlan) => void,
): Reach {
  const [reach, setReach] = useState<Reach>('reachable');
  const cb = useRef({ onState, onPlanned });
  cb.current = { onState, onPlanned };
  const watched = useRef<UpgradeRun | null>(null);
  const run = u?.run ?? null;
  const running = run?.state === 'running';

  useEffect(() => {
    if (running) {
      watched.current = run;
      return;
    }
    const happened = whatHappened(watched.current, run);
    if (happened === null) return;
    watched.current = null;
    // Another release has another WebUI: this page's own code is the old one.
    if (happened === 'moved') window.location.reload();
    else if (u?.plan) cb.current.onPlanned(u.plan);
  }, [u, run, running]);

  useEffect(() => {
    if (!running) return;
    let live = true;
    let lost: number | null = null;
    let timer = 0;
    const look = async () => {
      try {
        const next = await getUpgrade();
        if (!live) return;
        lost = null;
        setReach('reachable');
        cb.current.onState(next);
      } catch {
        if (!live) return;
        lost ??= Date.now();
        setReach(Date.now() - lost > GIVE_UP_MS ? 'gone' : 'restarting');
      }
      if (live) timer = window.setTimeout(() => void look(), POLL_MS);
    };
    timer = window.setTimeout(() => void look(), POLL_MS);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [running]);

  return reach;
}
