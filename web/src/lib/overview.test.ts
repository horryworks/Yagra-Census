// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { coveragePercent } from './overview';

describe('coveragePercent', () => {
  it('rounds to a whole percent and says nothing for no devices', () => {
    expect(coveragePercent({ devices: 173, with_owner_and_service: 142 })).toBe('82%');
    expect(coveragePercent({ devices: 0, with_owner_and_service: 0 })).toBe('—');
  });
});
