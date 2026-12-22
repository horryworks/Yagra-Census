// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from 'vitest';
import en from '../locales/en/common.json';
import { ADAPTER_FORMS, ADAPTERS, edgeRcUrl } from './adapters';

describe('adapters', () => {
  it('names every adapter, its settings and its secret in words', () => {
    for (const a of ADAPTERS) {
      expect(en.adapters, a).toHaveProperty(a);
      const form = ADAPTER_FORMS[a];
      expect(en.sources.secret, form.secret).toHaveProperty(form.secret);
      expect(en.sources.bad.secret, form.secret).toHaveProperty(form.secret);
      for (const o of form.options) expect(en.sources.options, o.key).toHaveProperty(o.key);
    }
  });

  it('reads the server out of an .edgerc section', () => {
    const section = '[default]\nclient_secret = a=\nhost = akab-example.luna.akamaiapis.net\n';
    expect(edgeRcUrl(section)).toBe('https://akab-example.luna.akamaiapis.net');
    expect(edgeRcUrl('host = https://akab-example.luna.akamaiapis.net/')).toBe(
      'https://akab-example.luna.akamaiapis.net',
    );
    expect(edgeRcUrl('client_token = x')).toBeUndefined();
  });
});
