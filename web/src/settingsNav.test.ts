// SPDX-License-Identifier: AGPL-3.0-only
import { afterEach, describe, expect, it, vi } from 'vitest';
import { rememberSettingsPage, SETTINGS_PAGES, settingsLanding, visiblePages } from './settingsNav';

function withStorage() {
  const held = new Map<string, string>();
  vi.stubGlobal('window', {
    localStorage: {
      getItem: (k: string) => held.get(k) ?? null,
      setItem: (k: string, v: string) => void held.set(k, v),
    },
  });
}

afterEach(() => vi.unstubAllGlobals());

describe('settings pages', () => {
  it('opens the page opened last, while it is still open to the person', () => {
    withStorage();
    const last = SETTINGS_PAGES[SETTINGS_PAGES.length - 1];
    rememberSettingsPage(last.part);
    expect(settingsLanding(() => true)).toBe(last.path);
    const others = visiblePages((p) => p !== last.read);
    expect(settingsLanding((p) => p !== last.read)).toBe((others[0] ?? SETTINGS_PAGES[0]).path);
  });

  it('opens the first page when nothing is remembered', () => {
    expect(settingsLanding(() => true)).toBe(SETTINGS_PAGES[0].path);
  });
});
