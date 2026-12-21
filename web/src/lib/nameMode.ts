// SPDX-License-Identifier: AGPL-3.0-only
// Whether places read in English or in the local language (ADR-015). One choice for the whole
// WebUI, made on the Sites tree or in Preferences. It is kept with the signed-in user (ADR-022)
// and in this browser; a place with no local name reads in English either way.

import { useSyncExternalStore } from 'react';

export type NameMode = 'en' | 'local';

const KEY = 'census.names';
const listeners = new Set<() => void>();

function storage(): Storage | undefined {
  return typeof window === 'undefined' ? undefined : window.localStorage;
}

/** The remembered choice; anything unreadable is English. */
export function readNameMode(store: Pick<Storage, 'getItem'> | undefined = storage()): NameMode {
  try {
    return store?.getItem(KEY) === 'local' ? 'local' : 'en';
  } catch {
    return 'en';
  }
}

export function setNameMode(mode: NameMode, store: Pick<Storage, 'setItem'> | undefined = storage()): void {
  try {
    store?.setItem(KEY, mode);
  } catch {
    // Private mode or a full quota: the choice lasts until the page is left.
  }
  current = mode;
  listeners.forEach((l) => l());
}

let current: NameMode | null = null;

function snapshot(): NameMode {
  current ??= readNameMode();
  return current;
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** Calls `l` with each new choice (the session keeps it in the signed-in user's preferences). */
export function onNameModeChange(l: (mode: NameMode) => void): () => void {
  return subscribe(() => l(snapshot()));
}

/** The current choice, re-rendering the caller when it changes. */
export function useNameMode(): NameMode {
  return useSyncExternalStore(subscribe, snapshot, () => 'en' as const);
}

/** The name to show: the local one when chosen and present, otherwise the English one. */
export function pickName<T extends string | null>(name: T, local: string | null | undefined, mode: NameMode): T | string {
  return mode === 'local' && local ? local : name;
}
