// SPDX-License-Identifier: AGPL-3.0-only
// Custom fields on a CI (ADR-022, Settings › Fields & tags): which apply to a kind, the edit
// dialog's text values, and what changed. The server checks every value again.

import type { CustomField, CustomValue } from '../services/api';

/** The fields a CI of `kind` takes: those for every kind, and those naming it. */
export function fieldsFor(all: CustomField[], kind: string): CustomField[] {
  return all.filter((f) => takes(f, kind));
}

/** Whether a CI of `kind` may be given a value for the field. */
export function takes(f: CustomField, kind: string): boolean {
  return f.kinds.length === 0 || f.kinds.includes(kind);
}

/** The fields a CI shows: those its kind takes, and those it still has a value for from when they
 *  did apply. The latter can only be cleared (ADR-028). */
export function fieldsOf(
  all: CustomField[],
  kind: string,
  values: Record<string, CustomValue>,
): CustomField[] {
  return all.filter((f) => takes(f, kind) || values[f.key] !== undefined);
}

/** The dialog's values: every field as text, '' when the CI has none. */
export function customDraft(
  values: Record<string, CustomValue>,
  fields: CustomField[],
): Record<string, string> {
  return Object.fromEntries(
    fields.map((f) => [f.key, values[f.key] === undefined ? '' : String(values[f.key])]),
  );
}

/** Only what the person changed: the new value, or null to remove one. A number that does not
 *  read as one is sent as text, so the server names the field. */
export function customChange(
  values: Record<string, CustomValue>,
  draft: Record<string, string>,
  fields: CustomField[],
): Record<string, CustomValue | null> {
  const out: Record<string, CustomValue | null> = {};
  for (const f of fields) {
    const text = (draft[f.key] ?? '').trim();
    const before = values[f.key] === undefined ? '' : String(values[f.key]);
    if (text === before) continue;
    if (text === '') {
      out[f.key] = null;
    } else if (f.format === 'number') {
      const n = Number(text);
      out[f.key] = Number.isFinite(n) ? n : text;
    } else {
      out[f.key] = text;
    }
  }
  return out;
}
