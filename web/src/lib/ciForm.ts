// SPDX-License-Identifier: AGPL-3.0-only
// The decisions behind the CI screens, kept out of the `.tsx` so they can be tested alone.

import type { TFunction } from 'i18next';
import { ApiError, type CiVocabulary } from '../services/api';

/** The kinds a person may create, in the server's order. */
export function creatableKinds(v: CiVocabulary): string[] {
  return v.kinds.filter((k) => k.creatable).map((k) => k.kind);
}

/** The lifecycles a new CI may start in: a CI is not created already retired. */
export function startingLifecycles(v: CiVocabulary): string[] {
  return v.lifecycles.filter((l) => l !== 'retired');
}

/** The fields the edit dialog draws, in order: those it knows how to edit that the kind lets a
 *  person write (ADR-010: a field the device owns is never in the dialog). */
const EDITABLE = ['name', 'lifecycle', 'place_id', 'owner_team_id'] as const;
export type EditableField = (typeof EDITABLE)[number];

export function editableFields(v: CiVocabulary, kind: string): EditableField[] {
  const writable = v.kinds.find((k) => k.kind === kind)?.writable ?? [];
  return EDITABLE.filter((f) => writable.includes(f));
}

/** The dialog's values. A reference the person cleared is ''. */
export interface CiDraft {
  name: string;
  lifecycle: string;
  place_id: string;
  owner_team_id: string;
}

export interface CiChangeSet {
  name?: string;
  lifecycle?: string;
  place_id?: string | null;
  owner_team_id?: string | null;
}

/** Only what the person changed, so an untouched field is never written (or audited). */
export function changedFields(
  before: { name: string; lifecycle: string; place_id?: string | null; owner_team_id?: string | null },
  draft: Partial<CiDraft>,
  fields: EditableField[],
): CiChangeSet {
  const out: CiChangeSet = {};
  if (fields.includes('name') && draft.name !== undefined) {
    const name = draft.name.trim();
    if (name !== before.name) out.name = name;
  }
  if (fields.includes('lifecycle') && draft.lifecycle !== undefined && draft.lifecycle !== before.lifecycle) {
    out.lifecycle = draft.lifecycle;
  }
  for (const f of ['place_id', 'owner_team_id'] as const) {
    if (!fields.includes(f) || draft[f] === undefined) continue;
    const next = draft[f] || null;
    if (next !== (before[f] ?? null)) out[f] = next;
  }
  return out;
}

/** Error codes the screens have a sentence for; anything else reads as the generic failure. */
const KNOWN_CODES = [
  'database_unavailable',
  'invalid_value',
  'required',
  'unknown_reference',
  'kind_is_observed',
  'field_not_writable',
  'duplicate',
  'wrong_tier',
  'tier_takes_no_members',
  'place_is_observed',
  'already_running',
  'owned_by_source',
  'sources_paused',
  'upgrade_absent',
  'upgrade_stopped',
  'upgrade_request_failed',
  'unknown_release',
  'already_current',
  'plan_expired',
  'postgres_change',
  'intake_running',
  'version_mismatch',
  'below_floor',
  'schema_unknown',
  'last_admin',
  'password_too_short',
  'wrong_password',
  'token_still_active',
  'field_in_use',
  'unknown_field',
  'invalid_url',
  'forbidden',
] as const;

/** Where a refused save's message goes: under one field, or on the form's error line. */
export interface SaveError {
  field: string | null;
  message: string;
}

export function saveError(e: unknown, t: TFunction): SaveError {
  if (e instanceof ApiError) {
    const known = (KNOWN_CODES as readonly string[]).includes(e.code);
    const message = t(known ? `errors.${e.code}` : 'errors.generic');
    // A field-level problem with a field the form shows sits under it; the rest on the error line.
    if (
      (e.field === 'name' || e.field === 'alias') &&
      ['invalid_value', 'required', 'duplicate'].includes(e.code)
    ) {
      return { field: e.field, message };
    }
    return { field: null, message };
  }
  return { field: null, message: t('errors.unreachable') };
}
