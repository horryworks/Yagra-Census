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

async function call<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, init);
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

export function createCi(ci: NewCi): Promise<Ci> {
  return call<Ci>('/api/v1/cis', sendJson('POST', ci));
}

/** The ledger fields `PATCH` takes; only what changed is sent. */
export interface CiChange {
  name?: string;
  lifecycle?: string;
  place_id?: string | null;
  owner_team_id?: string | null;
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
  const res = await fetch(url, body === undefined ? { method } : sendJson(method, body));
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

export function createSource(s: SourceFields & { adapter: string; name: string; url: string; token: string }): Promise<Source> {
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

/** The addresses a prefix holds, in its VRF (`''` for the table without a name). */
export function listAddressesWithin(cidr: string, vrf: string | null): Promise<IpAddress[]> {
  const q = new URLSearchParams({ within: cidr, vrf: vrf ?? '' });
  return call<IpAddress[]>(`/api/v1/ip-addresses?${q}`);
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
