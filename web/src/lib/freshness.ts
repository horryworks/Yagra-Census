// SPDX-License-Identifier: AGPL-3.0-only
// How long ago something was seen, in the person's language: an observed value always carries
// its source and its freshness (ADR-010).

const STEPS: [Intl.RelativeTimeFormatUnit, number][] = [
  ['second', 60],
  ['minute', 60],
  ['hour', 24],
  ['day', 30],
  ['month', 12],
  ['year', Infinity],
];

/** "6 minutes ago", "in 3 hours". `at` and `now` are instants. */
export function ago(at: Date, now: Date, lang: string): string {
  let n = (at.getTime() - now.getTime()) / 1000;
  const fmt = new Intl.RelativeTimeFormat(lang, { numeric: 'auto' });
  for (const [unit, size] of STEPS) {
    if (Math.abs(n) < size) return fmt.format(Math.round(n), unit);
    n /= size;
  }
  return fmt.format(Math.round(n), 'year');
}
