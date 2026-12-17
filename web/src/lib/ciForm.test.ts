// SPDX-License-Identifier: AGPL-3.0-only
import type { TFunction } from 'i18next';
import { describe, expect, it } from 'vitest';
import en from '../locales/en/common.json';
import { ApiError, type CiVocabulary } from '../services/api';
import {
  changedFields,
  creatableKinds,
  editableFields,
  saveError,
  startingLifecycles,
} from './ciForm';

const vocab: CiVocabulary = {
  kinds: [
    { kind: 'network_device', creatable: true, writable: ['name'] },
    { kind: 'pc', creatable: false, writable: ['owner_team_id'] },
    { kind: 'circuit', creatable: true, writable: ['name'] },
  ],
  lifecycles: ['planned', 'active', 'spare', 'retired'],
};

// Returns the English text, so a key the locale lacks shows up as a failed lookup.
const t = ((key: string) =>
  key.split('.').reduce<unknown>((o, k) => (o as Record<string, unknown>)?.[k], en) ??
  `MISSING ${key}`) as unknown as TFunction;

describe('ciForm', () => {
  it('offers only the kinds a person may create, and no retired start', () => {
    expect(creatableKinds(vocab)).toEqual(['network_device', 'circuit']);
    expect(startingLifecycles(vocab)).toEqual(['planned', 'active', 'spare']);
  });

  it('edits only the fields the kind lets a person write', () => {
    expect(editableFields(vocab, 'network_device')).toEqual(['name']);
    expect(editableFields(vocab, 'pc')).toEqual([]);
    expect(editableFields(vocab, 'nothing')).toEqual([]);
  });

  it('sends only what changed, with the name trimmed', () => {
    const before = { name: 'sw-01', lifecycle: 'active' };
    const both = ['name', 'lifecycle'] as const;
    expect(changedFields(before, { name: ' sw-01 ', lifecycle: 'active' }, [...both])).toEqual({});
    expect(changedFields(before, { name: 'sw-02', lifecycle: 'retired' }, [...both])).toEqual({
      name: 'sw-02',
      lifecycle: 'retired',
    });
    // A field the dialog did not draw is never sent.
    expect(changedFields(before, { name: 'sw-02', lifecycle: 'spare' }, ['lifecycle'])).toEqual({
      lifecycle: 'spare',
    });
  });

  it('puts a bad name under the name field and the rest on the error line', () => {
    expect(saveError(new ApiError(422, 'required', 'name'), t)).toEqual({
      field: 'name',
      message: en.errors.required,
    });
    expect(saveError(new ApiError(422, 'unknown_reference'), t)).toEqual({
      field: null,
      message: en.errors.unknown_reference,
    });
    expect(saveError(new ApiError(503, 'database_unavailable'), t).message).toBe(
      en.errors.database_unavailable,
    );
  });

  it('reads an unknown code as the generic failure and a network error as unreachable', () => {
    expect(saveError(new ApiError(500, 'something_new'), t).message).toBe(en.errors.generic);
    expect(saveError(new TypeError('Failed to fetch'), t).message).toBe(en.errors.unreachable);
  });
});
