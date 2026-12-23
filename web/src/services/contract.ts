// SPDX-License-Identifier: AGPL-3.0-only
// The hand-written response types against those the server describes (ADR-029). Types only: when a
// field is added, dropped or renamed on one side alone, or changes its type, `tsc` fails here and
// names the type. After a change in Rust: `UPDATE_OPENAPI=1 cargo test the_committed_document_is_current`,
// then `npm run generate:api`.

import type { components } from '../api/schema';
import type * as api from './api';

type Schemas = components['schemas'];

/** `true` when both have the same fields and what the screen expects fits what the server says. */
type Matches<Hand, Server> = [keyof Hand] extends [keyof Server]
  ? [keyof Server] extends [keyof Hand]
    ? Hand extends Server
      ? true
      : 'a field has another type'
    : { missingHere: Exclude<keyof Server, keyof Hand> }
  : { notSent: Exclude<keyof Hand, keyof Server> };

type AllTrue<T extends Record<string, true>> = T;

// `CiVocabulary` is not here: the screens keep an item's kind as plain text.
export type Contract = AllTrue<{
  About: Matches<api.About, Schemas['About']>;
  Ci: Matches<api.Ci, Schemas['Ci']>;
  CiPage: Matches<api.CiPage, Schemas['CiPage']>;
  CiService: Matches<api.CiService, Schemas['CiService']>;
  HistoryEntry: Matches<api.HistoryEntry, Schemas['HistoryEntry']>;
  Place: Matches<api.Place, Schemas['Place']>;
  RecordSource: Matches<api.RecordSource, Schemas['RecordSource']>;
  GeoEntry: Matches<api.GeoEntry, Schemas['GeoEntry']>;
  TimeZone: Matches<api.TimeZone, Schemas['TimeZone']>;
  PlaceAlias: Matches<api.PlaceAlias, Schemas['PlaceAlias']>;
  Rack: Matches<api.Rack, Schemas['Rack']>;
  Team: Matches<api.Team, Schemas['Team']>;
  Person: Matches<api.Person, Schemas['Person']>;
  Party: Matches<api.Party, Schemas['Party']>;
  Service: Matches<api.Service, Schemas['Service']>;
  ServiceMember: Matches<api.ServiceMember, Schemas['ServiceMember']>;
  Overview: Matches<api.Overview, Schemas['Overview']>;
  ReviewItem: Matches<api.ReviewItem, Schemas['ReviewItem']>;
  SourceRun: Matches<api.SourceRun, Schemas['SourceRun']>;
  Source: Matches<api.Source, Schemas['Source']>;
  Observation: Matches<api.Observation, Schemas['Observation']>;
  Prefix: Matches<api.Prefix, Schemas['Prefix']>;
  IpAddress: Matches<api.IpAddress, Schemas['IpAddress']>;
  Contract: Matches<api.Contract, Schemas['Contract']>;
  Entitlement: Matches<api.Entitlement, Schemas['Entitlement']>;
  ContractDetail: Matches<api.ContractDetail, Schemas['ContractDetail']>;
  ApiToken: Matches<api.ApiToken, Schemas['ApiToken']>;
  AuditEntry: Matches<api.AuditEntry, Schemas['AuditEntry']>;
}>;
