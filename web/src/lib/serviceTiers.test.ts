// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { isTier, takesMembers, tierAbove, tierBelow } from './serviceTiers';

describe('serviceTiers', () => {
  it('links each tier only to its neighbours', () => {
    expect(tierBelow('business')).toBe('application');
    expect(tierBelow('application')).toBe('technical');
    expect(tierBelow('technical')).toBeNull();
    expect(tierAbove('business')).toBeNull();
    expect(tierAbove('technical')).toBe('application');
    expect(tierBelow('galaxy')).toBeNull();
  });

  it('takes configuration items only below the business tier', () => {
    expect(takesMembers('business')).toBe(false);
    expect(takesMembers('application')).toBe(true);
    expect(isTier('technical')).toBe(true);
    expect(isTier('x')).toBe(false);
  });
});
