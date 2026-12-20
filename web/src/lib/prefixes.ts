// SPDX-License-Identifier: AGPL-3.0-only
// The prefix tree (ADR-019). The server stores no parent: a prefix's parent is the smallest one in
// the same VRF that holds it, worked out here from the list. Prefixes in a VRF sit under that
// VRF's node; those in no VRF sit at the top.

import type { Prefix } from '../services/api';

export interface Range {
  family: 4 | 6;
  network: bigint;
  length: number;
}

function parseV4(s: string): bigint | null {
  const parts = s.split('.');
  if (parts.length !== 4) return null;
  let n = 0n;
  for (const p of parts) {
    if (!/^\d{1,3}$/.test(p) || Number(p) > 255) return null;
    n = (n << 8n) | BigInt(Number(p));
  }
  return n;
}

function parseV6(s: string): bigint | null {
  const halves = s.split('::');
  if (halves.length > 2) return null;
  const words = (h: string) => (h === '' ? [] : h.split(':'));
  const head = words(halves[0]);
  const tail = halves.length === 2 ? words(halves[1]) : [];
  const missing = 8 - head.length - tail.length;
  if ((halves.length === 2 && missing < 1) || (halves.length === 1 && missing !== 0)) return null;
  const all = [...head, ...Array<string>(halves.length === 2 ? missing : 0).fill('0'), ...tail];
  let n = 0n;
  for (const w of all) {
    if (!/^[0-9a-fA-F]{1,4}$/.test(w)) return null;
    n = (n << 16n) | BigInt(parseInt(w, 16));
  }
  return n;
}

/** `192.0.2.0/24` or `2001:db8::/32` as numbers; null for anything else. */
export function parseCidr(cidr: string): Range | null {
  const [addr, len, extra] = cidr.trim().split('/');
  if (extra !== undefined || len === undefined || !/^\d{1,3}$/.test(len)) return null;
  const length = Number(len);
  if (addr.includes(':')) {
    const network = parseV6(addr);
    return network === null || length > 128 ? null : { family: 6, network, length };
  }
  const network = parseV4(addr);
  return network === null || length > 32 ? null : { family: 4, network, length };
}

const bits = (r: Range) => (r.family === 4 ? 32 : 128);

/** Whether `outer` holds `inner` and is wider than it. */
export function holds(outer: Range, inner: Range): boolean {
  if (outer.family !== inner.family || outer.length >= inner.length) return false;
  const shift = BigInt(bits(outer) - outer.length);
  return outer.network >> shift === inner.network >> shift;
}

/** How many addresses a range spans: 256 for a /24. */
export function size(r: Range): bigint {
  return 1n << BigInt(bits(r) - r.length);
}

/** A row of the prefix tree: a prefix, or the VRF that groups some. */
export type PrefixNode =
  | { id: string; parent_id: string | null; kind: 'prefix'; prefix: Prefix }
  | { id: string; parent_id: string | null; kind: 'vrf'; vrf: string };

export const vrfNodeId = (vrf: string) => `vrf:${vrf}`;

/** The tree's rows in order: prefixes in no VRF first, then each VRF; within, by address. */
export function prefixTree(prefixes: Prefix[]): PrefixNode[] {
  const parsed = prefixes
    .map((p) => ({ p, r: parseCidr(p.cidr) }))
    .filter((x): x is { p: Prefix; r: Range } => x.r !== null);
  parsed.sort(
    (a, b) =>
      (a.p.vrf ?? '').localeCompare(b.p.vrf ?? '') ||
      a.r.family - b.r.family ||
      (a.r.network < b.r.network ? -1 : a.r.network > b.r.network ? 1 : 0) ||
      a.r.length - b.r.length,
  );
  const out: PrefixNode[] = [];
  const vrfs: PrefixNode[] = [];
  // Sorted by address and then width, a prefix's ancestors are the open ones before it.
  let stack: { id: string; r: Range }[] = [];
  let vrf: string | null | undefined;
  for (const { p, r } of parsed) {
    if (p.vrf !== vrf) {
      vrf = p.vrf;
      stack = [];
      if (p.vrf !== null) vrfs.push({ id: vrfNodeId(p.vrf), parent_id: null, kind: 'vrf', vrf: p.vrf });
    }
    while (stack.length > 0 && !holds(stack[stack.length - 1].r, r)) stack.pop();
    const top = stack[stack.length - 1];
    const parent = top ? top.id : p.vrf !== null ? vrfNodeId(p.vrf) : null;
    out.push({ id: p.id, parent_id: parent, kind: 'prefix', prefix: p });
    stack.push({ id: p.id, r });
  }
  // The VRF nodes go after the prefixes in no VRF, each just before its own.
  const plain = out.filter((n) => n.kind === 'prefix' && n.prefix.vrf === null);
  const grouped = vrfs.flatMap((v) => [
    v,
    ...out.filter((n) => n.kind === 'prefix' && n.prefix.vrf === (v as { vrf: string }).vrf),
  ]);
  return [...plain, ...grouped];
}

/** "9 of 62" for IPv4 (network and broadcast left out from /30 down); the count alone for IPv6. */
export function usage(p: Prefix): { used: number; of: bigint | null } {
  const r = parseCidr(p.cidr);
  if (!r || r.family === 6) return { used: p.address_count, of: null };
  const all = size(r);
  return { used: p.address_count, of: r.length <= 30 ? all - 2n : all };
}
