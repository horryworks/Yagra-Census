// SPDX-License-Identifier: AGPL-3.0-only
// The signed-in user's context and the hooks that read it (ADR-022). `SessionGate` provides it.

import { createContext, useContext } from 'react';
import type { Me, Preferences, Privilege } from '../../services/api';

export interface SessionValue {
  me: Me;
  can: (p: Privilege) => boolean;
  setPreferences: (p: Preferences) => Promise<void>;
  signOut: () => Promise<void>;
}

export const SessionContext = createContext<SessionValue | null>(null);

export function useSession(): SessionValue {
  const v = useContext(SessionContext);
  if (!v) throw new Error('useSession outside SessionGate');
  return v;
}

/** Whether the signed-in user may do `p`. */
export function useCan(p: Privilege): boolean {
  return useContext(SessionContext)?.can(p) ?? false;
}
