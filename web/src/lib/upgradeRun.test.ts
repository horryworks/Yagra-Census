// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import type { UpgradeRun } from '../services/api';
import { runTitleKey, whatHappened } from './upgradeRun';

const run = (over: Partial<UpgradeRun>): UpgradeRun => ({
  id: 'a',
  mode: 'apply',
  tag: 'v0.2.0',
  from: 'v0.1.0',
  state: 'running',
  step: 'verify',
  error: null,
  detail: null,
  backup: null,
  started_at: '2026-12-22T00:00:00Z',
  updated_at: '2026-12-22T00:00:00Z',
  ...over,
});

describe('the end of a run', () => {
  it('reloads or shows the plan only for the run this page was watching', () => {
    const done = run({ state: 'succeeded' });
    expect(whatHappened(run({}), done)).toBe('moved');
    expect(whatHappened(run({ mode: 'plan' }), run({ mode: 'plan', state: 'succeeded' }))).toBe(
      'planned',
    );
    expect(whatHappened(null, done)).toBeNull();
    expect(whatHappened(run({ id: 'b' }), done)).toBeNull();
    expect(whatHappened(run({}), run({ state: 'failed' }))).toBeNull();
  });

  it('reads as failed once Census has not come back', () => {
    expect(runTitleKey(run({}), false)).toBe('settings.upgrade.moving');
    expect(runTitleKey(run({}), true)).toBe('settings.upgrade.moveFailed');
    expect(runTitleKey(run({ mode: 'plan', state: 'failed' }), false)).toBe(
      'settings.upgrade.planFailed',
    );
  });
});
