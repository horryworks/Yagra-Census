// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import type { Prefix } from '../services/api';
import { holds, parseCidr, prefixTree, size, usage } from './prefixes';

function prefix(id: string, cidr: string, vrf: string | null = null, address_count = 0): Prefix {
  return {
    id,
    cidr,
    vrf,
    site_id: null,
    site_name: null,
    status: 'active',
    description: null,
    address_count,
    source: null,
  };
}

describe('prefixes', () => {
  it('reads IPv4 and IPv6 ranges', () => {
    expect(parseCidr('192.0.2.0/24')).toEqual({ family: 4, network: 0xc0000200n, length: 24 });
    expect(parseCidr('2001:db8::/32')?.network).toBe(0x20010db8n << 96n);
    expect(parseCidr('::/0')).toEqual({ family: 6, network: 0n, length: 0 });
    expect(parseCidr('192.0.2.0')).toBeNull();
    expect(parseCidr('192.0.2.0/33')).toBeNull();
    expect(parseCidr('2001:db8::1::/64')).toBeNull();
  });

  it('knows which range holds which', () => {
    const a = parseCidr('192.0.2.0/24')!;
    expect(holds(a, parseCidr('192.0.2.128/26')!)).toBe(true);
    expect(holds(a, parseCidr('198.51.100.0/26')!)).toBe(false);
    expect(holds(a, a)).toBe(false);
    expect(holds(a, parseCidr('2001:db8::/64')!)).toBe(false);
    expect(size(a)).toBe(256n);
  });

  it('nests each prefix under the smallest one in its VRF that holds it', () => {
    const rows = prefixTree([
      prefix('c', '192.0.2.128/26'),
      prefix('m', '10.255.0.0/16', 'mgmt'),
      prefix('a', '192.0.2.0/24'),
      prefix('b', '192.0.2.0/25'),
      prefix('d', '192.0.2.192/27'),
      prefix('e', '198.51.100.0/24'),
      prefix('x', '192.0.2.0/24', 'mgmt'),
    ]);
    const parent = Object.fromEntries(rows.map((r) => [r.id, r.parent_id]));
    expect(parent).toEqual({
      a: null,
      b: 'a',
      c: 'a',
      d: 'a',
      e: null,
      'vrf:mgmt': null,
      m: 'vrf:mgmt',
      x: 'vrf:mgmt',
    });
    // Prefixes in no VRF come first, by address; then the VRF and its own.
    expect(rows.map((r) => r.id)).toEqual(['a', 'b', 'c', 'd', 'e', 'vrf:mgmt', 'm', 'x']);
  });

  it('counts usable IPv4 addresses and leaves IPv6 uncounted', () => {
    expect(usage(prefix('a', '192.0.2.128/26', null, 9))).toEqual({ used: 9, of: 62n });
    expect(usage(prefix('a', '192.0.2.0/31', null, 1))).toEqual({ used: 1, of: 2n });
    expect(usage(prefix('a', '2001:db8::/64', null, 3))).toEqual({ used: 3, of: null });
  });
});
