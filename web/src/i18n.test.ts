// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import en from './locales/en/common.json';
import ja from './locales/ja/common.json';

function keys(o: object, prefix = ''): string[] {
  return Object.entries(o).flatMap(([k, v]) =>
    typeof v === 'object' && v !== null ? keys(v, `${prefix}${k}.`) : [`${prefix}${k}`],
  );
}

describe('locales', () => {
  it('EN and JA carry the same keys', () => {
    expect(keys(ja).sort()).toEqual(keys(en).sort());
  });
});
