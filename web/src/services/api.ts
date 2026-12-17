// SPDX-License-Identifier: AGPL-3.0-only
// The WebUI's only seam to census-core. Components never call fetch() themselves.
// Response types are hand-written for now; they become generated from the OpenAPI document
// (as in Yagra, ADR-035) once there is one.

export interface About {
  product: string;
  version: string;
}

/** A refused request: the server's error code, and the field at fault when it named one. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    readonly field?: string,
  ) {
    super(field ? `${code} (${field})` : code);
  }
}

async function call<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, init);
  if (!res.ok) {
    let code = 'http_error';
    let field: string | undefined;
    try {
      const body = (await res.json()) as { error?: unknown; field?: unknown };
      if (typeof body.error === 'string') code = body.error;
      if (typeof body.field === 'string') field = body.field;
    } catch {
      // Not JSON (a proxy's error page): the status alone says what happened.
    }
    throw new ApiError(res.status, code, field);
  }
  return (await res.json()) as T;
}

function sendJson(method: string, body: unknown): RequestInit {
  return { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) };
}

export function getAbout(): Promise<About> {
  return call<About>('/api/v1/about');
}

/** Whether the server's database answers (`/readyz`, proxied by the dev server). */
export async function isReady(): Promise<boolean> {
  const res = await fetch('/readyz');
  return res.ok;
}

// --- Configuration items (ADR-009) ---

export interface Ci {
  id: string;
  kind: string;
  name: string;
  lifecycle: string;
  review: string;
  place_id: string | null;
  owner_team_id: string | null;
  created_at: string;
  updated_at: string;
  retired_at: string | null;
}

export interface CiPage {
  items: Ci[];
  /** Pass as `after` for the next page; absent on the last one. */
  next_after?: string;
}

export interface KindInfo {
  kind: string;
  creatable: boolean;
  writable: string[];
}

/** The kinds and lifecycles, and what a person may do with each, from the server's authority
 *  table. The screen keeps no copy of its own. */
export interface CiVocabulary {
  kinds: KindInfo[];
  lifecycles: string[];
}

export interface NewCi {
  kind: string;
  name: string;
  lifecycle?: string;
}

export function getCiVocabulary(): Promise<CiVocabulary> {
  return call<CiVocabulary>('/api/v1/ci-vocabulary');
}

export function listCis(q: { kind?: string; after?: string; limit?: number } = {}): Promise<CiPage> {
  const params = new URLSearchParams();
  if (q.kind) params.set('kind', q.kind);
  if (q.after) params.set('after', q.after);
  if (q.limit) params.set('limit', String(q.limit));
  const qs = params.toString();
  return call<CiPage>(`/api/v1/cis${qs ? `?${qs}` : ''}`);
}

export function createCi(ci: NewCi): Promise<Ci> {
  return call<Ci>('/api/v1/cis', sendJson('POST', ci));
}

/** The ledger fields `PATCH` takes; only what changed is sent. */
export interface CiChange {
  name?: string;
  lifecycle?: string;
}

export function getCi(id: string): Promise<Ci> {
  return call<Ci>(`/api/v1/cis/${encodeURIComponent(id)}`);
}

export function updateCi(id: string, change: CiChange): Promise<Ci> {
  return call<Ci>(`/api/v1/cis/${encodeURIComponent(id)}`, sendJson('PATCH', change));
}
