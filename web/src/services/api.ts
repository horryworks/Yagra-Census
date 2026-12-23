// SPDX-License-Identifier: AGPL-3.0-only
// The WebUI's only seam to census-core. Components never call fetch() themselves.
// Response types are written by hand, narrower than the server's text columns; `contract.ts` checks
// them against the ones generated from the OpenAPI document (ADR-029).

import { localStore } from '../lib/browserStorage';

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

/** The ApiError for a refused response: the server's code and field, or the status alone. */
async function refused(res: Response): Promise<ApiError> {
  let code = 'http_error';
  let field: string | undefined;
  try {
    const body = (await res.json()) as { error?: unknown; field?: unknown };
    if (typeof body.error === 'string') code = body.error;
    if (typeof body.field === 'string') field = body.field;
  } catch {
    // Not JSON (a proxy's error page): the status alone says what happened.
  }
  return new ApiError(res.status, code, field);
}

// --- Who is asking (ADR-022) ---
// The session token is a bearer kept in this browser (as in Yagra: no cookie, so nothing for
// another site to ride on). A 401 on any call means it no longer signs anyone in: it is dropped
// and the app goes back to the sign-in screen.

const TOKEN_KEY = 'census.token';
let onUnauthorized: () => void = () => {};
/** The token where the browser keeps nothing: the sign-in lasts until the page is left. */
let unstoredToken: string | null = null;

export function getToken(): string | null {
  return unstoredToken ?? localStore()?.getItem(TOKEN_KEY) ?? null;
}

export function setToken(token: string | null): void {
  unstoredToken = null;
  const store = localStore();
  if (!token) {
    store?.removeItem(TOKEN_KEY);
    return;
  }
  try {
    if (!store) throw new Error('no storage');
    store.setItem(TOKEN_KEY, token);
  } catch {
    // Site data blocked, or full.
    unstoredToken = token;
  }
}

/** What to do when the server says the token signs no one in. */
export function setOnUnauthorized(fn: () => void): void {
  onUnauthorized = fn;
}

function withAuth(init?: RequestInit): RequestInit {
  const token = getToken();
  if (!token) return init ?? {};
  const headers = new Headers(init?.headers);
  headers.set('authorization', `Bearer ${token}`);
  return { ...init, headers };
}

async function authedFetch(url: string, init?: RequestInit): Promise<Response> {
  const hadToken = getToken() !== null;
  const res = await fetch(url, withAuth(init));
  if (res.status === 401 && hadToken) {
    setToken(null);
    onUnauthorized();
  }
  return res;
}

async function call<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await authedFetch(url, init);
  if (!res.ok) throw await refused(res);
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
  place_name: string | null;
  /** The place's name in the local language, when it has one (ADR-015). */
  place_name_local: string | null;
  owner_team_name: string | null;
  /** What the item's source says (ADR-010: shown as observed). Null when none sees it. */
  observed_vendor: string | null;
  observed_model: string | null;
  observed_os: string | null;
  observed_os_version: string | null;
  /** Whether a WAF protects it, for a published host name (ADR-026). */
  observed_protection: Protection | null;
  observed_policies: string[] | null;
  created_at: string;
  updated_at: string;
  retired_at: string | null;
  /** Values of the custom fields (Settings › Fields & tags), by key. */
  custom: Record<string, CustomValue>;
}

export type Protection = 'protected' | 'no_match_target' | 'unprotected';

export type CustomValue = string | number;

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

export interface CiQuery {
  kind?: string;
  q?: string;
  place_id?: string;
  owner_team_id?: string;
  after?: string;
  limit?: number;
}

export function listCis(q: CiQuery = {}): Promise<CiPage> {
  const params = new URLSearchParams();
  if (q.kind) params.set('kind', q.kind);
  if (q.q) params.set('q', q.q);
  if (q.place_id) params.set('place_id', q.place_id);
  if (q.owner_team_id) params.set('owner_team_id', q.owner_team_id);
  if (q.after) params.set('after', q.after);
  if (q.limit) params.set('limit', String(q.limit));
  const qs = params.toString();
  return call<CiPage>(`/api/v1/cis${qs ? `?${qs}` : ''}`);
}

/** Every page of the list, 500 at a time (the most the server gives at once). */
export async function listAllCis(query: CiQuery = {}): Promise<Ci[]> {
  const out: Ci[] = [];
  let after: string | undefined;
  do {
    const page = await listCis({ ...query, limit: 500, after });
    out.push(...page.items);
    after = page.next_after;
  } while (after);
  return out;
}

export function createCi(ci: NewCi): Promise<Ci> {
  return call<Ci>('/api/v1/cis', sendJson('POST', ci));
}

/** The ledger fields `PATCH` takes; only what changed is sent. */
export interface CiChange {
  name?: string;
  lifecycle?: string;
  place_id?: string | null;
  owner_team_id?: string | null;
  /** Custom values to set; null removes one. */
  custom?: Record<string, CustomValue | null>;
}

export function getCi(id: string): Promise<Ci> {
  return call<Ci>(`/api/v1/cis/${encodeURIComponent(id)}`);
}

export function updateCi(id: string, change: CiChange): Promise<Ci> {
  return call<Ci>(`/api/v1/cis/${encodeURIComponent(id)}`, sendJson('PATCH', change));
}

export interface CiService {
  id: string;
  name: string;
  tier: string;
  criticality: number;
  /** `member`: the CI is in it. `through`: reached by following what supports what (ADR-012). */
  relation: 'member' | 'through';
}

export interface HistoryEntry {
  at: string;
  actor: string;
  action: string;
  before: Record<string, unknown> | null;
  after: Record<string, unknown> | null;
}

export function getCiServices(id: string): Promise<CiService[]> {
  return call<CiService[]>(`/api/v1/cis/${encodeURIComponent(id)}/services`);
}

export function getCiHistory(id: string): Promise<HistoryEntry[]> {
  return call<HistoryEntry[]>(`/api/v1/cis/${encodeURIComponent(id)}/history`);
}

/** A write that answers 204 No Content. */
async function send(url: string, method: string, body?: unknown): Promise<void> {
  const res = await authedFetch(url, body === undefined ? { method } : sendJson(method, body));
  if (!res.ok) throw await refused(res);
}

// --- Places (ADR-011) ---

export interface Place {
  id: string;
  parent_id: string | null;
  level: string;
  /** English for a country or state (from the bundled ISO 3166 list); `names` has the rest. */
  name: string;
  /** ISO 3166 code of a country or state; null for every other level (ADR-013). */
  code: string | null;
  /** The code a person gives a site, unique among sites; null for every other level (ADR-014). */
  site_code: string | null;
  ci_count: number;
  /** In the local language; sites, buildings and rooms only (ADR-015). */
  name_local: string | null;
  /** IANA zone (`Asia/Tokyo`); a site only, as are the fields below. */
  time_zone: string | null;
  latitude: number | null;
  longitude: number | null;
  postal_code: string | null;
  address: string | null;
  address_local: string | null;
  /** planned, active or retired (ADR-019). */
  status: PlaceStatus;
  /** The source that fills it, when one does; its fields are then the source's. */
  source: RecordSource | null;
  names?: Record<string, string>;
}

export type PlaceStatus = 'planned' | 'active' | 'retired';
export const PLACE_STATUSES: readonly PlaceStatus[] = ['planned', 'active', 'retired'];

/** The source behind a record (ADR-019). `gone_at` set: it no longer sends it. */
export interface RecordSource {
  id: string;
  name: string;
  last_seen: string;
  gone_at: string | null;
}

/** Whether a source still fills the record, so that its fields are not a person's to write. */
export function isOwned(r: { source: RecordSource | null }): boolean {
  return r.source !== null && r.source.gone_at === null;
}

/** A country or state in the bundled ISO 3166 list. */
export interface GeoEntry {
  code: string;
  en: string;
  ja?: string;
}

export function listCountries(): Promise<GeoEntry[]> {
  return call<GeoEntry[]>('/api/v1/geo/countries');
}

/** An IANA time zone and the country it belongs to (none for `UTC`). */
export interface TimeZone {
  zone: string;
  country?: string;
}

export function listTimeZones(): Promise<TimeZone[]> {
  return call<TimeZone[]>('/api/v1/geo/time-zones');
}

export function listStates(country: string): Promise<GeoEntry[]> {
  return call<GeoEntry[]>(`/api/v1/geo/countries/${encodeURIComponent(country)}/states`);
}

export interface PlaceAlias {
  id: string;
  place_id: string;
  alias: string;
}

export interface Rack {
  id: string;
  place_id: string;
  name: string;
}

export function listPlaces(): Promise<Place[]> {
  return call<Place[]>('/api/v1/places');
}

/** What a person adds to a place beyond its name (ADR-015). `null` or an empty string clears. */
export interface PlaceDetails {
  name_local?: string | null;
  time_zone?: string | null;
  latitude?: number | null;
  longitude?: number | null;
  postal_code?: string | null;
  address?: string | null;
  address_local?: string | null;
}

export function createPlace(
  p: {
    level: string;
    name?: string;
    code?: string;
    site_code?: string;
    parent_id?: string | null;
    status?: PlaceStatus;
  } & PlaceDetails,
): Promise<Place> {
  return call<Place>('/api/v1/places', sendJson('POST', p));
}

export function updatePlace(
  id: string,
  p: { name?: string; parent_id?: string | null; site_code?: string | null; status?: PlaceStatus } & PlaceDetails,
): Promise<Place> {
  return call<Place>(`/api/v1/places/${encodeURIComponent(id)}`, sendJson('PATCH', p));
}

/** Removes an empty place; one with something in it is refused with `place_not_empty`. */
export function deletePlace(id: string): Promise<void> {
  return send(`/api/v1/places/${encodeURIComponent(id)}`, 'DELETE');
}

export function listAliases(placeId: string): Promise<PlaceAlias[]> {
  return call<PlaceAlias[]>(`/api/v1/places/${encodeURIComponent(placeId)}/aliases`);
}

export function addAlias(placeId: string, alias: string): Promise<PlaceAlias> {
  return call<PlaceAlias>(
    `/api/v1/places/${encodeURIComponent(placeId)}/aliases`,
    sendJson('POST', { alias }),
  );
}

export function removeAlias(id: string): Promise<void> {
  return send(`/api/v1/place-aliases/${encodeURIComponent(id)}`, 'DELETE');
}

export function listRacks(): Promise<Rack[]> {
  return call<Rack[]>('/api/v1/racks');
}

export function addRack(placeId: string, name: string): Promise<Rack> {
  return call<Rack>('/api/v1/racks', sendJson('POST', { place_id: placeId, name }));
}

/** Removes a rack with nothing in it. */
export function removeRack(id: string): Promise<void> {
  return send(`/api/v1/racks/${id}`, 'DELETE');
}

// --- Teams, people and vendors (ADR-011, ADR-016) ---

export interface Team {
  id: string;
  name: string;
  ci_count: number;
  service_count: number;
  member_count: number;
}

export interface Person {
  id: string;
  /** In English; `name_local` is the same name in the local language. */
  name: string;
  name_local: string | null;
  email: string | null;
  /** The teams this person is in. */
  team_ids: string[];
  /** The identity source that fills name and address, if one does. */
  source: RecordSource | null;
}

export interface PersonFields {
  name?: string;
  name_local?: string | null;
  email?: string | null;
}

export interface Party {
  id: string;
  name: string;
  support: string | null;
}

export function listTeams(): Promise<Team[]> {
  return call<Team[]>('/api/v1/teams');
}

export function addTeam(name: string): Promise<Team> {
  return call<Team>('/api/v1/teams', sendJson('POST', { name }));
}

export function renameTeam(id: string, name: string): Promise<Team> {
  return call<Team>(`/api/v1/teams/${encodeURIComponent(id)}`, sendJson('PATCH', { name }));
}

export function addTeamMember(teamId: string, personId: string): Promise<void> {
  return send(`/api/v1/teams/${encodeURIComponent(teamId)}/members/${encodeURIComponent(personId)}`, 'PUT');
}

export function removeTeamMember(teamId: string, personId: string): Promise<void> {
  return send(`/api/v1/teams/${encodeURIComponent(teamId)}/members/${encodeURIComponent(personId)}`, 'DELETE');
}

export function listPeople(): Promise<Person[]> {
  return call<Person[]>('/api/v1/people');
}

export function addPerson(p: PersonFields & { name: string }): Promise<Person> {
  return call<Person>('/api/v1/people', sendJson('POST', p));
}

export function updatePerson(id: string, p: PersonFields): Promise<Person> {
  return call<Person>(`/api/v1/people/${encodeURIComponent(id)}`, sendJson('PATCH', p));
}

export function listParties(): Promise<Party[]> {
  return call<Party[]>('/api/v1/parties');
}

export function addParty(p: { name: string; support?: string | null }): Promise<Party> {
  return call<Party>('/api/v1/parties', sendJson('POST', p));
}

export function updateParty(id: string, p: { name?: string; support?: string | null }): Promise<Party> {
  return call<Party>(`/api/v1/parties/${encodeURIComponent(id)}`, sendJson('PATCH', p));
}

// --- Services (ADR-011) ---

export interface Service {
  id: string;
  tier: string;
  name: string;
  criticality: number;
  owner_team_id: string | null;
  owner_team_name: string | null;
  member_count: number;
  /** Services one tier down that support this one. */
  supported_by: string[];
  /** Services one tier up that this one supports. */
  supports: string[];
}

/** What a person sets on a service. The tier is set once, at creation. */
export interface ServiceFields {
  name?: string;
  criticality?: number;
  owner_team_id?: string | null;
}

export interface ServiceMember {
  id: string;
  kind: string;
  name: string;
  lifecycle: string;
  place_name: string | null;
  place_name_local: string | null;
}

export function listServices(): Promise<Service[]> {
  return call<Service[]>('/api/v1/services');
}

export function createService(s: ServiceFields & { tier: string }): Promise<Service> {
  return call<Service>('/api/v1/services', sendJson('POST', s));
}

export function updateService(id: string, s: ServiceFields): Promise<Service> {
  return call<Service>(`/api/v1/services/${encodeURIComponent(id)}`, sendJson('PATCH', s));
}

export function listMembers(serviceId: string): Promise<ServiceMember[]> {
  return call<ServiceMember[]>(`/api/v1/services/${encodeURIComponent(serviceId)}/members`);
}

export function addMember(serviceId: string, ciId: string): Promise<void> {
  return send(
    `/api/v1/services/${encodeURIComponent(serviceId)}/members/${encodeURIComponent(ciId)}`,
    'PUT',
  );
}

export function removeMember(serviceId: string, ciId: string): Promise<void> {
  return send(
    `/api/v1/services/${encodeURIComponent(serviceId)}/members/${encodeURIComponent(ciId)}`,
    'DELETE',
  );
}

/** `lowerId` (one tier down) comes to support `upperId`. */
export function addDependency(upperId: string, lowerId: string): Promise<void> {
  return send(
    `/api/v1/services/${encodeURIComponent(upperId)}/dependencies/${encodeURIComponent(lowerId)}`,
    'PUT',
  );
}

export function removeDependency(upperId: string, lowerId: string): Promise<void> {
  return send(
    `/api/v1/services/${encodeURIComponent(upperId)}/dependencies/${encodeURIComponent(lowerId)}`,
    'DELETE',
  );
}

// --- Read-only views (ADR-011) ---

export interface Overview {
  kinds: { kind: string; count: number }[];
  review_open: number;
  sources: number;
  coverage: { devices: number; with_owner_and_service: number };
}

export interface ReviewItem {
  id: string;
  kind: string;
  ci_id: string | null;
  ci_name: string | null;
  field: string | null;
  status: string;
  created_at: string;
}

export interface SourceRun {
  id: string;
  trigger: 'manual' | 'schedule';
  status: 'running' | 'ok' | 'failed';
  /** Why it failed, as a code: unreachable, auth, http, bad_response, ingest, interrupted. */
  error: string | null;
  error_status: number | null;
  started_at: string;
  finished_at: string | null;
  seen: number;
  new_objects: number;
  gone: number;
  linked: number;
  created_cis: number;
  candidates: number;
  sites: number;
  prefixes: number;
  addresses: number;
  /** Sent but not taken: Census has the record from elsewhere, or it came twice. */
  skipped: number;
  contracts: number;
  people: number;
}

export interface Source {
  id: string;
  delivery: string;
  /** The pull adapter (yagra, netbox); null for manual entry, push and CSV. */
  adapter: string | null;
  tool_label: string | null;
  name: string;
  precedence: number;
  enabled: boolean;
  url: string | null;
  has_token: boolean;
  /** Certificates trusted for this source (PEM): one the server presents exactly is pinned. */
  ca_cert: string | null;
  /** The adapter's settings that are not secret (a tenant id, a region, a list of BMCs). */
  options: Record<string, string | string[]>;
  /** Hours between scheduled runs; null is by hand only. */
  interval_hours: number | null;
  next_run_at: string | null;
  objects: number;
  linked: number;
  last_seen: string | null;
  last_run: SourceRun | null;
}

export interface SourceFields {
  name?: string;
  url?: string;
  /** Blank on an edit keeps the stored token; it is never read back. */
  token?: string;
  interval_hours?: number | null;
  enabled?: boolean;
  ca_cert?: string | null;
  options?: Record<string, string>;
}

/** What one source sees of a CI. */
export interface Observation {
  source_id: string;
  source_name: string;
  external_id: string;
  object_kind: string;
  hostname: string | null;
  vendor: string | null;
  model: string | null;
  serials: string[];
  os: string | null;
  os_version: string | null;
  primary_ip: string | null;
  place_hint: string | null;
  first_seen: string;
  last_seen: string;
  gone_at: string | null;
  linked_by: 'auto' | 'person';
  rule: string | null;
  /** What a WAF says of a published host name (ADR-026); null for anything else. */
  protection: Protection | null;
  configurations: { name: string; version: number | null }[] | null;
  policies: string[] | null;
}

export function getOverview(): Promise<Overview> {
  return call<Overview>('/api/v1/overview');
}

export function listReviewItems(status: 'open' | 'resolved' = 'open'): Promise<ReviewItem[]> {
  return call<ReviewItem[]>(`/api/v1/review-items?status=${status}`);
}

export function listSources(): Promise<Source[]> {
  return call<Source[]>('/api/v1/sources');
}

export function createSource(s: SourceFields & { adapter: string; name: string; token: string }): Promise<Source> {
  return call<Source>('/api/v1/sources', sendJson('POST', s));
}

export function updateSource(id: string, s: SourceFields): Promise<Source> {
  return call<Source>(`/api/v1/sources/${encodeURIComponent(id)}`, sendJson('PATCH', s));
}

export function runSource(id: string): Promise<SourceRun> {
  return call<SourceRun>(`/api/v1/sources/${encodeURIComponent(id)}/runs`, { method: 'POST' });
}

export function listObservations(ciId: string): Promise<Observation[]> {
  return call<Observation[]>(`/api/v1/cis/${encodeURIComponent(ciId)}/observations`);
}

// --- IPAM (ADR-019) ---

export type PrefixStatus = 'container' | 'active' | 'reserved' | 'deprecated';
export const PREFIX_STATUSES: readonly PrefixStatus[] = ['container', 'active', 'reserved', 'deprecated'];
export type AddressStatus = 'active' | 'reserved' | 'deprecated' | 'dhcp' | 'slaac';
export const ADDRESS_STATUSES: readonly AddressStatus[] = ['active', 'reserved', 'deprecated', 'dhcp', 'slaac'];

export interface Prefix {
  id: string;
  /** `192.0.2.0/24`, `2001:db8::/32`. */
  cidr: string;
  vrf: string | null;
  site_id: string | null;
  site_name: string | null;
  status: PrefixStatus;
  description: string | null;
  /** Addresses in the same VRF it holds, its children's included. */
  address_count: number;
  source: RecordSource | null;
}

export interface PrefixFields {
  cidr?: string;
  vrf?: string | null;
  site_id?: string | null;
  status?: PrefixStatus;
  description?: string | null;
}

export function listPrefixes(): Promise<Prefix[]> {
  return call<Prefix[]>('/api/v1/prefixes');
}

export function createPrefix(p: PrefixFields & { cidr: string }): Promise<Prefix> {
  return call<Prefix>('/api/v1/prefixes', sendJson('POST', p));
}

export function updatePrefix(id: string, p: PrefixFields): Promise<Prefix> {
  return call<Prefix>(`/api/v1/prefixes/${encodeURIComponent(id)}`, sendJson('PATCH', p));
}

export function deletePrefix(id: string): Promise<void> {
  return send(`/api/v1/prefixes/${encodeURIComponent(id)}`, 'DELETE');
}

export interface IpAddress {
  id: string;
  /** The host alone (`192.0.2.10`); `prefix_length` is its mask. */
  address: string;
  prefix_length: number;
  vrf: string | null;
  status: AddressStatus;
  dns_name: string | null;
  description: string | null;
  ci_id: string | null;
  ci_name: string | null;
  source: RecordSource | null;
}

export interface AddressFields {
  /** `192.0.2.10/24`, or the host alone for a whole-address length. */
  address?: string;
  vrf?: string | null;
  status?: AddressStatus;
  dns_name?: string | null;
  description?: string | null;
  ci_id?: string | null;
}

/** The most addresses the server gives at once. */
const ADDRESS_PAGE = 5000;

/** Every page of the addresses `query` names. */
async function allAddresses(query: Record<string, string>): Promise<IpAddress[]> {
  const byId = new Map<string, IpAddress>();
  for (let offset = 0; ; offset += ADDRESS_PAGE) {
    const q = new URLSearchParams({ ...query, limit: String(ADDRESS_PAGE), offset: String(offset) });
    const page = await call<IpAddress[]>(`/api/v1/ip-addresses?${q}`);
    // A row added while the pages are read moves the rest: one may come twice.
    for (const a of page) byId.set(a.id, a);
    if (page.length < ADDRESS_PAGE) return [...byId.values()];
  }
}

/** The addresses a prefix holds, in its VRF (`''` for the table without a name). */
export function listAddressesWithin(cidr: string, vrf: string | null): Promise<IpAddress[]> {
  return allAddresses({ within: cidr, vrf: vrf ?? '' });
}

/** Every address, in every VRF (the IPAM › IP addresses list). */
export function listAddresses(): Promise<IpAddress[]> {
  return allAddresses({});
}

export function createAddress(a: AddressFields & { address: string }): Promise<IpAddress> {
  return call<IpAddress>('/api/v1/ip-addresses', sendJson('POST', a));
}

export function updateAddress(id: string, a: AddressFields): Promise<IpAddress> {
  return call<IpAddress>(`/api/v1/ip-addresses/${encodeURIComponent(id)}`, sendJson('PATCH', a));
}

export function deleteAddress(id: string): Promise<void> {
  return send(`/api/v1/ip-addresses/${encodeURIComponent(id)}`, 'DELETE');
}

// --- Contracts and licences (ADR-021) ---

export type ContractKind =
  | 'license'
  | 'subscription'
  | 'maintenance'
  | 'support'
  | 'circuit'
  | 'certificate'
  | 'domain';
export const CONTRACT_KINDS: readonly ContractKind[] = [
  'license',
  'subscription',
  'maintenance',
  'support',
  'circuit',
  'certificate',
  'domain',
];
export type Decision = 'undecided' | 'considering' | 'renew' | 'reduce' | 'cancel';
export const DECISIONS: readonly Decision[] = ['undecided', 'considering', 'renew', 'reduce', 'cancel'];

export interface Contract {
  id: string;
  name: string;
  kind: ContractKind;
  party_id: string | null;
  party_name: string | null;
  reference: string | null;
  /** `YYYY-MM-DD`. */
  starts_on: string | null;
  ends_on: string | null;
  /** What the source says of it, as it says it ("OK", "License Required"). */
  source_status: string | null;
  decision: Decision;
  owner_team_id: string | null;
  owner_team_name: string | null;
  /** How many days before the end notice must be given. */
  notice_days: number | null;
  notes: string | null;
  entitlement_count: number;
  source: RecordSource | null;
}

export interface Entitlement {
  id: string;
  product: string;
  binds_to: 'person' | 'ci' | 'pool';
  metric: string;
  quantity: number | null;
  in_use: number | null;
  ends_on: string | null;
  scope: string | null;
}

export interface ContractDetail extends Contract {
  entitlements: Entitlement[];
}

/** What a person writes on a contract: the meaning, never what its source fills. */
export interface ContractMeaning {
  decision?: Decision;
  owner_team_id?: string | null;
  notice_days?: number | null;
  notes?: string | null;
}

export function listContracts(): Promise<Contract[]> {
  return call<Contract[]>('/api/v1/contracts');
}

export function getContract(id: string): Promise<ContractDetail> {
  return call<ContractDetail>(`/api/v1/contracts/${encodeURIComponent(id)}`);
}

export function updateContract(id: string, m: ContractMeaning): Promise<Contract> {
  return call<Contract>(`/api/v1/contracts/${encodeURIComponent(id)}`, sendJson('PATCH', m));
}

/** Contracts ending within `months` (3, 6 or 12), and those past their end not cancelled. */
export function listRenewals(months: 3 | 6 | 12): Promise<Contract[]> {
  return call<Contract[]>(`/api/v1/renewals?months=${months}`);
}

// --- Sign-in and the signed-in user (ADR-022) ---

export type Privilege =
  | 'read'
  | 'edit_ledger'
  | 'decide_review'
  | 'edit_contracts'
  | 'see_amounts'
  | 'manage_sources'
  | 'manage_settings'
  | 'manage_access'
  | 'read_audit';

export type Role = 'admin' | 'editor' | 'finance' | 'viewer';

export interface Preferences {
  language?: 'en' | 'ja';
  theme?: 'system' | 'light' | 'dark';
  place_names?: 'english' | 'local';
}

export interface Me {
  id: string;
  username: string;
  display_name: string;
  email: string | null;
  role: Role;
  auth_source: 'local' | 'oidc';
  preferences: Preferences;
  privileges: Privilege[];
  /** The API token's name when signed in with one. */
  token: string | null;
}

export interface SignInOptions {
  local: boolean;
  sso: boolean;
}

export function getSignInOptions(): Promise<SignInOptions> {
  return call<SignInOptions>('/api/v1/session/options');
}

/** Signs in with a local password and keeps the session token. */
export async function signIn(username: string, password: string): Promise<void> {
  const r = await call<{ token: string }>(
    '/api/v1/session',
    sendJson('POST', { username, password }),
  );
  setToken(r.token);
}

export async function signOut(): Promise<void> {
  try {
    await send('/api/v1/session', 'DELETE');
  } finally {
    setToken(null);
  }
}

const SSO_STATE_KEY = 'census.ssoState';

/** Starts an IdP sign-in and gives its address. The state is remembered in this tab so that only the browser which
 *  started a sign-in can finish it (a callback link sent from elsewhere is refused: login CSRF). */
export async function beginSso(): Promise<string> {
  const url = (
    await call<{ url: string }>('/api/v1/session/oidc/begin', {
      method: 'POST',
    })
  ).url;
  const state = new URL(url).searchParams.get('state');
  if (!state) throw new Error('the IdP address carries no state');
  sessionStorage.setItem(SSO_STATE_KEY, state);
  return url;
}

/** True when `state` is the one this tab's own sign-in started; forgets it either way. */
export function takeSsoState(state: string): boolean {
  try {
    const mine = sessionStorage.getItem(SSO_STATE_KEY);
    sessionStorage.removeItem(SSO_STATE_KEY);
    return mine !== null && mine === state;
  } catch {
    // Site data blocked: nothing shows this tab started it.
    return false;
  }
}

export async function completeSso(code: string, state: string): Promise<void> {
  const r = await call<{ token: string }>(
    '/api/v1/session/oidc/callback',
    sendJson('POST', { code, state }),
  );
  setToken(r.token);
}

export function getMe(): Promise<Me> {
  return call<Me>('/api/v1/session');
}

export function savePreferences(p: Preferences): Promise<Preferences> {
  return call<Preferences>('/api/v1/session/preferences', sendJson('PATCH', p));
}

export function changePassword(current: string, next: string): Promise<void> {
  return send('/api/v1/session/password', 'PUT', { current, new: next });
}

export interface RoleTable {
  privileges: Privilege[];
  roles: { role: Role; privileges: Privilege[] }[];
}

export function getRoles(): Promise<RoleTable> {
  return call<RoleTable>('/api/v1/roles');
}

// --- Settings › Access (ADR-022) ---

export interface User {
  id: string;
  username: string;
  display_name: string;
  email: string | null;
  role: Role;
  auth_source: 'local' | 'oidc';
  enabled: boolean;
  person_id: string | null;
  person_name: string | null;
  last_sign_in_at: string | null;
}

export async function listUsers(): Promise<User[]> {
  return (await call<{ items: User[] }>('/api/v1/users')).items;
}

export interface NewUser {
  username: string;
  display_name: string;
  email?: string | null;
  role: Role;
  password: string;
  person_id?: string | null;
}

export function addUser(u: NewUser): Promise<User> {
  return call<User>('/api/v1/users', sendJson('POST', u));
}

export interface UserChange {
  display_name?: string;
  email?: string | null;
  role?: Role;
  enabled?: boolean;
  person_id?: string | null;
  password?: string;
}

export function updateUser(id: string, c: UserChange): Promise<User> {
  return call<User>(`/api/v1/users/${encodeURIComponent(id)}`, sendJson('PATCH', c));
}

export type TokenAccess = 'read' | 'write';
/** Where a token may be used: the REST API, or the MCP server for AI clients (ADR-029). */
export type TokenSurface = 'rest' | 'mcp';
export const TOKEN_SURFACES: readonly TokenSurface[] = ['rest', 'mcp'];

export interface ApiToken {
  id: string;
  name: string;
  access: TokenAccess;
  surfaces: TokenSurface[];
  owner_user_id: string;
  owner_name: string;
  expires_at: string | null;
  last_used_at: string | null;
  revoked_at: string | null;
  created_at: string;
}

export async function listApiTokens(): Promise<ApiToken[]> {
  return (await call<{ items: ApiToken[] }>('/api/v1/api-tokens')).items;
}

/** A new token, and its secret: shown this once, never again. */
export function addApiToken(t: {
  name: string;
  access: TokenAccess;
  surfaces: TokenSurface[];
  expires_at?: string | null;
}): Promise<ApiToken & { token: string }> {
  return call<ApiToken & { token: string }>('/api/v1/api-tokens', sendJson('POST', t));
}

export function revokeApiToken(id: string): Promise<ApiToken> {
  return call<ApiToken>(`/api/v1/api-tokens/${encodeURIComponent(id)}/revoke`, {
    method: 'POST',
  });
}

export function deleteApiToken(id: string): Promise<void> {
  return send(`/api/v1/api-tokens/${encodeURIComponent(id)}`, 'DELETE');
}

export interface RoleMapping {
  group: string;
  role: Role;
}

export interface AuthSettings {
  local_enabled: boolean;
  idle_hours: number;
  oidc: {
    enabled: boolean;
    issuer: string;
    client_id: string;
    has_client_secret: boolean;
    redirect_uri: string;
    scopes: string;
    groups_claim: string;
    role_map: RoleMapping[];
    default_role: Role | null;
  };
}

export type AuthSettingsChange = Partial<Omit<AuthSettings, 'oidc'>> & {
  oidc?: Partial<Omit<AuthSettings['oidc'], 'has_client_secret'>> & {
    client_secret?: string;
  };
};

export function getAuthSettings(): Promise<AuthSettings> {
  return call<AuthSettings>('/api/v1/settings/authentication');
}

export function saveAuthSettings(c: AuthSettingsChange): Promise<AuthSettings> {
  return call<AuthSettings>('/api/v1/settings/authentication', sendJson('PUT', c));
}

export interface AuditEntry {
  id: string;
  at: string;
  actor: string;
  via: 'webui' | 'api_token' | 'intake' | 'system' | null;
  entity: string;
  entity_id: string;
  action: 'create' | 'update' | 'delete' | 'sign_in' | 'revoke';
  label: string | null;
  before: unknown;
  after: unknown;
}

export interface AuditFilter {
  q?: string;
  action?: string;
  since?: string;
  before?: string;
}

function auditQuery(f: AuditFilter): string {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(f)) if (v) p.set(k, v);
  const q = p.toString();
  return q ? `?${q}` : '';
}

export function listAudit(f: AuditFilter): Promise<{ items: AuditEntry[]; next: string | null }> {
  return call(`/api/v1/audit${auditQuery(f)}`);
}

/** Downloads a file the API serves to signed-in callers only (a plain link would carry no token). */
async function download(url: string, fallbackName: string): Promise<void> {
  const res = await authedFetch(url);
  if (!res.ok) throw await refused(res);
  const blob = await res.blob();
  const name =
    /filename="([^"]+)"/.exec(res.headers.get('content-disposition') ?? '')?.[1] ?? fallbackName;
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = name;
  a.click();
  URL.revokeObjectURL(a.href);
}

export function downloadAuditCsv(f: AuditFilter): Promise<void> {
  return download(`/api/v1/audit.csv${auditQuery(f)}`, 'census-audit.csv');
}

// --- Settings › System (ADR-022) ---

export interface Health {
  database: { version: string; bytes: number };
  scheduler: { last_tick: string | null };
  sources: { active: number; failing: number };
  review_open: number;
  started_at: string;
  jobs: {
    key: 'intake' | 'retire_sweep';
    last_run: string | null;
    result?: string | null;
    found?: number;
  }[];
  storage: { key: string; rows: number; bytes: number }[];
}

export function getHealth(): Promise<Health> {
  return call<Health>('/api/v1/health');
}

export interface IntakeDefaults {
  retire: { kind: string; days: number | null; candidates: number }[];
  stale_days: number;
}

export function getIntakeDefaults(): Promise<IntakeDefaults> {
  return call<IntakeDefaults>('/api/v1/settings/intake');
}

export function saveIntakeDefaults(c: {
  retire_days?: Record<string, number>;
  stale_days?: number;
}): Promise<IntakeDefaults> {
  return call<IntakeDefaults>('/api/v1/settings/intake', sendJson('PUT', c));
}

export interface OutboundSettings {
  sources_paused: boolean;
  /** The proxy URL without its password (write-only); sending it back unchanged keeps it. */
  proxy: string;
  no_proxy: string;
  has_proxy_password?: boolean;
}

export function getOutboundSettings(): Promise<OutboundSettings> {
  return call<OutboundSettings>('/api/v1/settings/outbound');
}

export function saveOutboundSettings(c: Partial<OutboundSettings>): Promise<OutboundSettings> {
  return call<OutboundSettings>('/api/v1/settings/outbound', sendJson('PUT', c));
}

export interface Destination {
  destination: string;
  used_by:
    | { kind: 'source'; id: string; name: string }
    | { kind: 'sign_in' }
    | { kind: 'upgrade' };
  enabled: boolean;
  route: 'direct' | 'proxy';
  last: string | null;
  last_ok: boolean | null;
}

export function listOutbound(): Promise<{
  items: Destination[];
  proxy_from: 'environment' | 'settings';
}> {
  return call('/api/v1/outbound');
}

export type FieldFormat = 'text' | 'number' | 'date' | 'list';

export interface CustomField {
  id: string;
  key: string;
  label: string;
  format: FieldFormat;
  choices: string[];
  kinds: string[];
  in_use?: number;
}

export async function listCustomFields(): Promise<CustomField[]> {
  return (await call<{ items: CustomField[] }>('/api/v1/custom-fields')).items;
}

export function addCustomField(f: {
  key: string;
  label: string;
  format: FieldFormat;
  choices?: string[];
  kinds?: string[];
}): Promise<CustomField> {
  return call<CustomField>('/api/v1/custom-fields', sendJson('POST', f));
}

export function updateCustomField(
  id: string,
  f: { label?: string; choices?: string[]; kinds?: string[] },
): Promise<CustomField> {
  return call<CustomField>(`/api/v1/custom-fields/${encodeURIComponent(id)}`, sendJson('PATCH', f));
}

export function deleteCustomField(id: string): Promise<void> {
  return send(`/api/v1/custom-fields/${encodeURIComponent(id)}`, 'DELETE');
}

export function downloadLedgerExport(): Promise<void> {
  return download('/api/v1/export/ledger', 'census-ledger.json');
}

export interface Build {
  version: string;
  commit: string;
  schema: number | null;
}

export function getBuild(): Promise<Build> {
  return call<Build>('/api/v1/about/build');
}

/** Whether this deployment can upgrade itself from the WebUI (ADR-025). */
export const MECHANISMS = ['unsupported', 'absent', 'stopped', 'paused', 'ready'] as const;
export type Mechanism = (typeof MECHANISMS)[number];

export const BUILD_PROFILES = ['release', 'dev', 'unknown'] as const;
export type BuildProfile = (typeof BUILD_PROFILES)[number];

export const DIRECTIONS = ['upgrade', 'current', 'same', 'rollback'] as const;
export type Direction = (typeof DIRECTIONS)[number];

export interface Release {
  tag: string;
  direction: Direction;
  /** Older than what this database can still run. */
  below_floor: boolean;
}

export interface UpgradeSettings {
  enabled: boolean;
  daily_check: boolean;
}

/** A run's step and its failure: the words the shell side writes (`upgrade_run.rs`). */
export const UPGRADE_ERRORS = [
  'backup',
  'compose',
  'directory',
  'disk',
  'image',
  'intake_running',
  'interrupted',
  'no_answer',
  'not_healthy',
  'plan_expired',
  'postgres',
  'postgres_change',
  'postgres_major',
  'pull',
  'rejected',
  'returned',
  'start',
  'switch',
  'unexpected',
] as const;

/** The latest preparation or move. */
export interface UpgradeRun {
  id: string;
  mode: 'plan' | 'apply';
  tag: string;
  from: string | null;
  state: 'running' | 'succeeded' | 'failed';
  step: string;
  error: string | null;
  /** What Docker or the database said, one line. */
  detail: string | null;
  /** The backup's directory on the host. */
  backup: string | null;
  started_at: string;
  updated_at: string;
}

/** What moving to a fetched release would do. */
export interface UpgradePlan {
  id: string;
  tag: string;
  migrations: { version: number; description: string }[];
  postgres: { from: string; to: string } | null;
  can_return: boolean;
  blocker: 'version_mismatch' | 'below_floor' | 'schema_unknown' | null;
}

export interface UpgradeState {
  mechanism: Mechanism;
  version: string;
  commit: string;
  build_profile: BuildProfile;
  schema: {
    applied: number | null;
    embedded: number | null;
    /** Applied migrations this core does not know: only after going back to an older version. */
    ahead: number[];
    /** The oldest census-core this database can still run; `null` when any release can. */
    rollback_floor: string | null;
  };
  settings: UpgradeSettings;
  /** The last time the registry was asked; `error` is why that failed. */
  check: { at: string | null; error: string | null; error_status: number | null };
  /** Newest first, as the last good check found them. */
  releases: Release[];
  run: UpgradeRun | null;
  plan: UpgradePlan | null;
}

export function getUpgrade(): Promise<UpgradeState> {
  return call<UpgradeState>('/api/v1/system/upgrade');
}

/** Asks the registry now. A registry that does not answer is `check.error` in the result. */
export function checkReleases(): Promise<UpgradeState> {
  return call<UpgradeState>('/api/v1/system/upgrade/check', { method: 'POST' });
}

/** Fetches a release and looks at it; `run` follows it, and `plan` is what it found. */
export function planUpgrade(tag: string): Promise<UpgradeState> {
  return call<UpgradeState>('/api/v1/system/upgrade/plan', sendJson('POST', { tag }));
}

/** Moves to what a plan found, forward or back. */
export function applyUpgrade(plan: string, postgres_ok: boolean): Promise<UpgradeState> {
  return call<UpgradeState>('/api/v1/system/upgrade', sendJson('POST', { plan, postgres_ok }));
}

export function saveUpgradeSettings(c: Partial<UpgradeSettings>): Promise<UpgradeState> {
  return call<UpgradeState>('/api/v1/system/upgrade/settings', sendJson('PUT', c));
}

/** A resource a cloud source sees (ADR-024). Every field is the cloud's. */
export interface CloudResource {
  /** The observed object's id. */
  id: string;
  /** The CI it is linked to, once matching made or found one. */
  ci_id: string | null;
  name: string | null;
  resource_type: string | null;
  account: string | null;
  account_name: string | null;
  region: string | null;
  zone: string | null;
  tags: Record<string, unknown>;
  source_name: string;
  last_seen: string;
  services: { id: string; name: string }[];
}

/** An owning unit (project, account, subscription) and how many resources it holds. */
export interface CloudAccount {
  account: string;
  name: string | null;
  resources: number;
  last_seen: string;
}

export function listCloudResources(provider: string): Promise<CloudResource[]> {
  return call<CloudResource[]>(`/api/v1/cloud/${encodeURIComponent(provider)}/resources`);
}

export function listCloudAccounts(provider: string): Promise<CloudAccount[]> {
  return call<CloudAccount[]>(`/api/v1/cloud/${encodeURIComponent(provider)}/accounts`);
}
