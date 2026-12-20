// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { daysBetween, noticeBy, today, urgency } from './renewals';

describe('renewals', () => {
  it('counts calendar days between two dates', () => {
    expect(daysBetween('2026-12-21', '2027-01-20')).toBe(30);
    expect(daysBetween('2026-12-21', '2026-12-20')).toBe(-1);
    expect(daysBetween('2027-02-28', '2027-03-01')).toBe(1);
  });

  it('finds the day notice is due', () => {
    expect(noticeBy('2027-01-31', 30)).toBe('2027-01-01');
    expect(noticeBy('2027-03-01', 1)).toBe('2027-02-28');
  });

  it('writes today in local time', () => {
    expect(today(new Date(2027, 0, 5, 23, 59))).toBe('2027-01-05');
  });

  it('ranks how pressing a date is', () => {
    expect(urgency(-1)).toBe('past');
    expect(urgency(30)).toBe('soon');
    expect(urgency(31)).toBe('near');
    expect(urgency(91)).toBe('later');
  });
});
