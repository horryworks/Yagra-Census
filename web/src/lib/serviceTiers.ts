// SPDX-License-Identifier: AGPL-3.0-only
// The three service tiers, top down (ADR-012). Each is supported only by the one below it, and
// only the lower two take configuration items. The server enforces the same rule
// (`services.rs`); the screen uses it to offer only what the server would accept.

export const TIERS = ['business', 'application', 'technical'] as const;
export type Tier = (typeof TIERS)[number];

export function isTier(s: string | null | undefined): s is Tier {
  return (TIERS as readonly string[]).includes(s ?? '');
}

/** The tier that supports `tier`, if any. */
export function tierBelow(tier: string): Tier | null {
  const i = TIERS.indexOf(tier as Tier);
  return i >= 0 && i < TIERS.length - 1 ? TIERS[i + 1] : null;
}

/** The tier `tier` supports, if any. */
export function tierAbove(tier: string): Tier | null {
  const i = TIERS.indexOf(tier as Tier);
  return i > 0 ? TIERS[i - 1] : null;
}

export function takesMembers(tier: string): boolean {
  return tier !== 'business';
}
