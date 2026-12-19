// SPDX-License-Identifier: AGPL-3.0-only
// The overview's figures, worked out apart from the screen so they can be tested.

/** "82%", or "—" when there are no devices to count. */
export function coveragePercent(c: { devices: number; with_owner_and_service: number }): string {
  if (c.devices === 0) return '—';
  return `${Math.round((c.with_owner_and_service / c.devices) * 100)}%`;
}
