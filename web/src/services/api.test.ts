// SPDX-License-Identifier: AGPL-3.0-only
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, createCi, getCi, listCis, updateCi } from './api';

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
