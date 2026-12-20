// SPDX-License-Identifier: AGPL-3.0-only
// Dates on the renewal list (ADR-021): how many days are left, and by when notice must be given.
// Contract dates are calendar days (`YYYY-MM-DD`), counted in the person's own calendar.

/** Today as `YYYY-MM-DD` in local time. */
export function today(now: Date = new Date()): string {
  const p = (n: number) => String(n).padStart(2, '0');
  return `${now.getFullYear()}-${p(now.getMonth() + 1)}-${p(now.getDate())}`;
}

function dayNumber(iso: string): number {
  const [y, m, d] = iso.split('-').map(Number);
  return Math.round(Date.UTC(y, m - 1, d) / 86_400_000);
}

/** Days from `from` to `to`; negative once `to` has passed. */
export function daysBetween(from: string, to: string): number {
  return dayNumber(to) - dayNumber(from);
}

/** The day notice must be given by: `days` before the end. */
export function noticeBy(endsOn: string, days: number): string {
  const n = dayNumber(endsOn) - days;
  const d = new Date(n * 86_400_000);
  const p = (x: number) => String(x).padStart(2, '0');
  return `${d.getUTCFullYear()}-${p(d.getUTCMonth() + 1)}-${p(d.getUTCDate())}`;
}

/** How pressing a date is: past, within 30 days, within 90, or later. */
export function urgency(daysLeft: number): 'past' | 'soon' | 'near' | 'later' {
  if (daysLeft < 0) return 'past';
  if (daysLeft <= 30) return 'soon';
  if (daysLeft <= 90) return 'near';
  return 'later';
}
