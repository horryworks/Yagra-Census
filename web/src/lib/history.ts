// SPDX-License-Identifier: AGPL-3.0-only
// What one audit entry changed, field by field, for a CI's history.

/** The CI fields a history row names, in the order it names them. */
const FIELDS = ['name', 'lifecycle', 'place_id', 'owner_team_id'] as const;
export type HistoryField = (typeof FIELDS)[number];

export interface FieldChange {
  field: HistoryField | 'custom';
  /** Which custom field (Settings › Fields & tags), by its key. */
  key?: string;
  before: unknown;
  after: unknown;
}

/** The fields whose value differs between `before` and `after`. A creation lists the fields it
 *  set; fields outside the list (timestamps) are left out. */
export function fieldChanges(
  before: Record<string, unknown> | null,
  after: Record<string, unknown> | null,
): FieldChange[] {
  const out: FieldChange[] = [];
  for (const field of FIELDS) {
    const b = before?.[field] ?? null;
    const a = after?.[field] ?? null;
    if (b !== a && !(before === null && a === null)) out.push({ field, before: b, after: a });
  }
  const values = (row: Record<string, unknown> | null) =>
    (row?.custom ?? {}) as Record<string, unknown>;
  const [was, is] = [values(before), values(after)];
  // An entry that says nothing of the custom fields (a source's rename) changed none of them.
  if (after && 'custom' in after) {
    for (const key of [...new Set([...Object.keys(was), ...Object.keys(is)])].sort()) {
      const [b, a] = [was[key] ?? null, is[key] ?? null];
      if (b !== a) out.push({ field: 'custom', key, before: b, after: a });
    }
  }
  return out;
}
