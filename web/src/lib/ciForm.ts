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
 *  person write. Place and team join when their screens exist. */
const EDITABLE = ['name', 'lifecycle'] as const;
export type EditableField = (typeof EDITABLE)[number];

export function editableFields(v: CiVocabulary, kind: string): EditableField[] {
  const writable = v.kinds.find((k) => k.kind === kind)?.writable ?? [];
  return EDITABLE.filter((f) => writable.includes(f));
}

/** Only what the person changed, so an untouched field is never written (or audited). */
export function changedFields(
  before: { name: string; lifecycle: string },
  draft: { name: string; lifecycle: string },
  fields: EditableField[],
): { name?: string; lifecycle?: string } {
  const out: { name?: string; lifecycle?: string } = {};
  const name = draft.name.trim();
  if (fields.includes('name') && name !== before.name) out.name = name;
  if (fields.includes('lifecycle') && draft.lifecycle !== before.lifecycle) {
    out.lifecycle = draft.lifecycle;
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
    if (e.field === 'name' && (e.code === 'invalid_value' || e.code === 'required')) {
      return { field: 'name', message };
    }
    return { field: null, message };
  }
  return { field: null, message: t('errors.unreachable') };
}
