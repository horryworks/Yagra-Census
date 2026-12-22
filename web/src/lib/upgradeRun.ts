// SPDX-License-Identifier: AGPL-3.0-only
// The decisions behind the Upgrade page's run (ADR-025), kept out of the `.tsx` to be tested alone.

import type { UpgradeRun } from '../services/api';

/** Whether Census answers while a run goes. */
export type Reach = 'reachable' | 'restarting' | 'gone';

/** Longer than the updater gives the new core (10 minutes) and then takes to put the version
 *  before back: after this Census will not come back by itself. */
export const GIVE_UP_MS = 15 * 60 * 1000;

/** What the end of a run asks of this page, given the run it was watching: `moved` to load the new
 *  WebUI, `planned` to show the plan. A run this page never saw going asks for nothing, so that
 *  opening the page later does not reload it or raise a dialog. */
export function whatHappened(
  watched: UpgradeRun | null,
  now: UpgradeRun | null,
): 'moved' | 'planned' | null {
  if (!watched || !now || watched.id !== now.id || now.state !== 'succeeded') return null;
  return now.mode === 'apply' ? 'moved' : 'planned';
}

export function runTitleKey(run: UpgradeRun, gone: boolean): string {
  const apply = run.mode === 'apply';
  if (run.state === 'failed' || gone) {
    return apply ? 'settings.upgrade.moveFailed' : 'settings.upgrade.planFailed';
  }
  if (run.state === 'succeeded') return 'settings.upgrade.moved';
  return apply ? 'settings.upgrade.moving' : 'settings.upgrade.preparing';
}
