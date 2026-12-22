// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import type { CustomField } from '../services/api';
import { customChange, customDraft, fieldsFor, fieldsOf } from './customFields';

const field = (key: string, format: CustomField['format'], kinds: string[] = []): CustomField => ({
  id: key,
  key,
  label: key,
  format,
  choices: [],
  kinds,
});

describe('custom fields', () => {
  const all = [field('asset', 'text'), field('cost', 'number', ['server'])];

  it('applies a field to every kind or to the kinds it names', () => {
    expect(fieldsFor(all, 'server').map((f) => f.key)).toEqual(['asset', 'cost']);
    expect(fieldsFor(all, 'pc').map((f) => f.key)).toEqual(['asset']);
  });

  it('still shows a value left from when the field applied', () => {
    expect(fieldsOf(all, 'pc', {}).map((f) => f.key)).toEqual(['asset']);
    expect(fieldsOf(all, 'pc', { cost: 0 }).map((f) => f.key)).toEqual(['asset', 'cost']);
  });

  it('sends only changes, numbers as numbers and a cleared value as null', () => {
    const values = { asset: 'A-1', cost: 3 };
    const draft = customDraft(values, all);
    expect(draft).toEqual({ asset: 'A-1', cost: '3' });
    expect(customChange(values, draft, all)).toEqual({});
    expect(customChange(values, { asset: '', cost: '4.5' }, all)).toEqual({
      asset: null,
      cost: 4.5,
    });
    expect(customChange({}, { asset: ' B ', cost: 'x' }, all)).toEqual({
      asset: 'B',
      cost: 'x',
    });
  });
});
