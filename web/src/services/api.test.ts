// SPDX-License-Identifier: AGPL-3.0-only
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  ApiError,
  createCi,
  getCi,
  listAddresses,
  listAddressesWithin,
  listAllCis,
  listCis,
  updateCi,
} from './api';

function respond(status: number, body: unknown) {
  const fetchMock = vi.fn(async () => new Response(JSON.stringify(body), { status }));
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('api', () => {
  it('lists CIs with only the query it was given', async () => {
    const f = respond(200, { items: [] });
    await listCis();
    await listCis({ kind: 'circuit', after: 'abc', limit: 50 });
    expect(f.mock.calls.map((c) => (c as unknown[])[0])).toEqual([
      '/api/v1/cis',
      '/api/v1/cis?kind=circuit&after=abc&limit=50',
    ]);
  });

  it('reads every page of the CIs', async () => {
    const pages = [{ items: [{ id: '1' }], next_after: 'n1' }, { items: [{ id: '2' }] }];
    const f = vi.fn(async () => new Response(JSON.stringify(pages.shift()), { status: 200 }));
    vi.stubGlobal('fetch', f);
    expect((await listAllCis()).map((c) => c.id)).toEqual(['1', '2']);
    expect(f.mock.calls.map((c) => (c as unknown[])[0])).toEqual([
      '/api/v1/cis?limit=500',
      '/api/v1/cis?after=n1&limit=500',
    ]);
  });

  it('reads every page of the addresses', async () => {
    const full = Array.from({ length: 5000 }, (_, i) => ({ id: `a${i}` }));
    const pages = [full, [{ id: 'a4999' }, { id: 'a5000' }]];
    const f = vi.fn(async () => new Response(JSON.stringify(pages.shift()), { status: 200 }));
    vi.stubGlobal('fetch', f);
    expect(await listAddresses()).toHaveLength(5001);
    expect(f.mock.calls.map((c) => (c as unknown[])[0])).toEqual([
      '/api/v1/ip-addresses?limit=5000&offset=0',
      '/api/v1/ip-addresses?limit=5000&offset=5000',
    ]);
  });

  it('asks for the addresses of one prefix in its own VRF', async () => {
    const f = respond(200, []);
    await listAddressesWithin('192.0.2.0/24', null);
    expect((f.mock.calls[0] as unknown[])[0]).toBe(
      '/api/v1/ip-addresses?within=192.0.2.0%2F24&vrf=&limit=5000&offset=0',
    );
  });

  it('posts a new CI as JSON', async () => {
    const f = respond(201, { id: '1' });
    await createCi({ kind: 'circuit', name: 'wan-a' });
    const init = (f.mock.calls[0] as unknown[])[1] as RequestInit;
    expect(init.method).toBe('POST');
    expect(JSON.parse(init.body as string)).toEqual({ kind: 'circuit', name: 'wan-a' });
  });

  it('reads and patches one CI by id, sending only the change', async () => {
    const f = respond(200, { id: 'a/b' });
    await getCi('a/b');
    await updateCi('x', { lifecycle: 'retired' });
    expect((f.mock.calls[0] as unknown[])[0]).toBe('/api/v1/cis/a%2Fb');
    const init = (f.mock.calls[1] as unknown[])[1] as RequestInit;
    expect(init.method).toBe('PATCH');
    expect(JSON.parse(init.body as string)).toEqual({ lifecycle: 'retired' });
  });

  it('turns a refusal into an ApiError carrying the code and the field', async () => {
    respond(422, { error: 'field_not_writable', field: 'serial' });
    const e = await createCi({ kind: 'circuit', name: 'x' }).catch((x: unknown) => x);
    expect(e).toBeInstanceOf(ApiError);
    expect(e).toMatchObject({ status: 422, code: 'field_not_writable', field: 'serial' });
  });

  it('keeps the status when the error body is not JSON', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response('<html>bad gateway</html>', { status: 502 })));
    const e = await listCis().catch((x: unknown) => x);
    expect(e).toMatchObject({ status: 502, code: 'http_error' });
  });
});
