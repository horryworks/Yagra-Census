// SPDX-License-Identifier: AGPL-3.0-only
// What each pull adapter asks for (ADR-024), mirroring `intake/adapters.rs`: whether it has a URL,
// the URL to start from, its settings, and what its one secret is.

export type SecretKind = 'token' | 'clientSecret' | 'password' | 'serviceAccountKey' | 'secretKey' | 'edgeRc';

/** Secrets pasted over several lines, with what each looks like. */
export const MULTILINE_SECRETS: Partial<Record<SecretKind, string>> = {
  serviceAccountKey: '{ "type": "service_account", … }',
  edgeRc:
    'client_secret = …\nhost = akab-….luna.akamaiapis.net\naccess_token = akab-…\nclient_token = akab-…',
};

/** The server an `.edgerc` section names, as a URL: it fills in a URL left blank. */
export function edgeRcUrl(text: string): string | undefined {
  const host = /^\s*host\s*=\s*(?:https:\/\/)?([a-z0-9.-]+)/im.exec(text)?.[1];
  return host ? `https://${host}` : undefined;
}

export interface AdapterForm {
  /** False only for Redfish, which reads a list of BMCs instead. */
  url: boolean;
  /** Filled in for a new source when the tool has one public address. */
  urlDefault?: string;
  urlHint: string;
  /** Settings that are not secret, in the order the form asks for them. */
  options: { key: string; hint?: string; multiline?: boolean }[];
  secret: SecretKind;
}

export const ADAPTER_FORMS = {
  yagra: { url: true, urlHint: 'https://yagra.example.com', options: [], secret: 'token' },
  netbox: { url: true, urlHint: 'https://netbox.example.com', options: [], secret: 'token' },
  meraki: {
    url: true,
    urlDefault: 'https://api.meraki.com/api/v1',
    urlHint: 'https://api.meraki.com/api/v1',
    options: [],
    secret: 'token',
  },
  msgraph: {
    url: true,
    urlDefault: 'https://graph.microsoft.com',
    urlHint: 'https://graph.microsoft.com',
    options: [
      { key: 'tenant_id', hint: '00000000-0000-0000-0000-000000000000' },
      { key: 'client_id', hint: '00000000-0000-0000-0000-000000000000' },
    ],
    secret: 'clientSecret',
  },
  gcp: {
    url: true,
    urlDefault: 'https://cloudasset.googleapis.com',
    urlHint: 'https://cloudasset.googleapis.com',
    options: [{ key: 'scope', hint: 'organizations/123456789012' }],
    secret: 'serviceAccountKey',
  },
  vcenter: {
    url: true,
    urlHint: 'https://vcenter.example.com',
    options: [{ key: 'username', hint: 'census-ro@vsphere.local' }],
    secret: 'password',
  },
  proxmox: {
    url: true,
    urlHint: 'https://pve.example.com:8006',
    options: [{ key: 'token_id', hint: 'census@pve!readonly' }],
    secret: 'secretKey',
  },
  aws: {
    url: true,
    urlDefault: 'https://config.ap-northeast-1.amazonaws.com',
    urlHint: 'https://config.ap-northeast-1.amazonaws.com',
    options: [
      { key: 'access_key_id', hint: 'AKIAIOSFODNN7EXAMPLE' },
      { key: 'region', hint: 'ap-northeast-1' },
      { key: 'aggregator', hint: 'census-aggregator' },
    ],
    secret: 'secretKey',
  },
  huawei: {
    url: true,
    urlDefault: 'https://rms.myhuaweicloud.com',
    urlHint: 'https://rms.myhuaweicloud.com',
    options: [{ key: 'access_key' }, { key: 'domain_id' }, { key: 'aggregator_id' }],
    secret: 'secretKey',
  },
  redfish: {
    url: false,
    urlHint: '',
    options: [
      { key: 'username', hint: 'census-ro' },
      { key: 'hosts', hint: 'bmc-01.example.com\n192.0.2.21', multiline: true },
    ],
    secret: 'password',
  },
  akamai: {
    url: true,
    urlHint: 'https://akab-example.luna.akamaiapis.net',
    options: [],
    secret: 'edgeRc',
  },
} satisfies Record<string, AdapterForm>;

export type Adapter = keyof typeof ADAPTER_FORMS;
export const ADAPTERS = Object.keys(ADAPTER_FORMS) as Adapter[];

export function adapterForm(a: string | null): AdapterForm | undefined {
  return a && a in ADAPTER_FORMS ? (ADAPTER_FORMS as Record<string, AdapterForm>)[a] : undefined;
}
