// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { ago } from './freshness';

describe('ago', () => {
  const now = new Date('2026-12-19T12:00:00Z');
  const at = (s: number) => new Date(now.getTime() + s * 1000);

  it('picks the largest unit that fits', () => {
    expect(ago(at(-6 * 60), now, 'en')).toBe('6 minutes ago');
    expect(ago(at(-3 * 3600), now, 'en')).toBe('3 hours ago');
    expect(ago(at(-2 * 86400), now, 'en')).toBe('2 days ago');
    expect(ago(at(5 * 3600), now, 'en')).toBe('in 5 hours');
  });

  it('speaks the person’s language', () => {
    expect(ago(at(-6 * 60), now, 'ja')).toBe('6 分前');
  });
});
