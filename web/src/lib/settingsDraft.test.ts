// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import { takeSaved } from './settingsDraft';

describe('takeSaved', () => {
  it('takes the saved card from the server and leaves the other cards as typed', () => {
    const draft = { local_enabled: false, idle_hours: 4, oidc: { issuer: 'https://typed.example.com' } };
    const saved = { local_enabled: true, idle_hours: 5, oidc: { issuer: '' } };
    expect(takeSaved(draft, saved, { idle_hours: 4 })).toEqual({ ...draft, idle_hours: 5 });
  });
});
