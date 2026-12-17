// SPDX-License-Identifier: AGPL-3.0-only
// The WebUI's only seam to census-core. Components never call fetch() themselves.
// Response types are hand-written for now; they become generated from the OpenAPI document
// (as in Yagra, ADR-035) once the first domain endpoint lands.

export interface About {
  product: string;
  version: string;
}

export async function getAbout(): Promise<About> {
  const res = await fetch('/api/v1/about');
  if (!res.ok) throw new Error(`about: ${res.status}`);
  return (await res.json()) as About;
}

/** Whether the server's database answers (`/readyz`, proxied by the dev server). */
export async function isReady(): Promise<boolean> {
  const res = await fetch('/readyz');
  return res.ok;
}
