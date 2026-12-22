// SPDX-License-Identifier: AGPL-3.0-only
import { afterEach, describe, expect, it, vi } from 'vitest';
import { localStore } from './browserStorage';

function refusingWindow() {
  return Object.defineProperty({}, 'localStorage', {
    get() {
      throw new DOMException('denied', 'SecurityError');
    },
  });
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

describe('localStore', () => {
  it('is nothing when the browser refuses site data', () => {
    expect(localStore()).toBeUndefined();
    vi.stubGlobal('window', refusingWindow());
    expect(localStore()).toBeUndefined();
  });

  it('lets the modules that remember something load all the same', async () => {
    vi.stubGlobal('window', refusingWindow());
    vi.resetModules();
    const names = await import('./nameMode');
    expect(names.readNameMode()).toBe('en');
    await expect(import('../components/ui/SplitPane')).resolves.toBeDefined();
    await expect(import('../components/ui/TreeList')).resolves.toBeDefined();
  });

  it('keeps a sign-in for as long as the page is open', async () => {
    vi.stubGlobal('window', refusingWindow());
    vi.resetModules();
    const api = await import('../services/api');
    api.setToken('t1');
    expect(api.getToken()).toBe('t1');
    api.setToken(null);
    expect(api.getToken()).toBeNull();
  });
});
