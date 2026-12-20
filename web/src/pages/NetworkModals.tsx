// SPDX-License-Identifier: AGPL-3.0-only
// The Network screen's dialogs (ADR-019): add or change a prefix, add or change an address, and
// confirm removing either. Only records no source fills reach them.

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Field, Fields, FormError, FormFooter } from '../components/ui/Form';
import { Modal } from '../components/ui/Modal';
import { saveError } from '../lib/ciForm';
import {
  ADDRESS_STATUSES,
  ApiError,
  PREFIX_STATUSES,
  createAddress,
  createPrefix,
  deleteAddress,
  deletePrefix,
  updateAddress,
  updatePrefix,
  type AddressStatus,
  type IpAddress,
  type Place,
  type Prefix,
  type PrefixStatus,
} from '../services/api';

/** The field a refusal names, when the form shows it; otherwise the error line. */
function place<K extends string>(e: unknown, fields: readonly K[]): K | null {
  return e instanceof ApiError && e.field && (fields as readonly string[]).includes(e.field) ? (e.field as K) : null;
}

const PREFIX_FIELDS = ['cidr', 'vrf', 'site_id', 'description'] as const;
type PrefixField = (typeof PREFIX_FIELDS)[number];

export function PrefixModal({
  prefix,
  within,
  sites,
  onClose,
  onSaved,
}: {
  /** Present when changing one. */
  prefix?: Prefix;
  /** A new prefix inside this one: its VRF and site to start from. */
  within?: Prefix;
  sites: Place[];
  onClose: () => void;
  onSaved: (p: Prefix) => void;
}) {
  const { t } = useTranslation();
  const from = prefix ?? within;
  const [cidr, setCidr] = useState(prefix?.cidr ?? '');
  const [vrf, setVrf] = useState(from?.vrf ?? '');
  const [site, setSite] = useState(from?.site_id ?? '');
  const [status, setStatus] = useState<PrefixStatus>(prefix?.status ?? 'active');
  const [description, setDescription] = useState(prefix?.description ?? '');
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<Partial<Record<PrefixField, string>>>({});
  const [formError, setFormError] = useState<string | null>(null);

  const submit = async () => {
    setBusy(true);
    setErrors({});
    setFormError(null);
    const body = {
      cidr: cidr.trim(),
      vrf: vrf.trim() || null,
      site_id: site || null,
      status,
      description: description.trim() || null,
    };
    try {
      onSaved(prefix ? await updatePrefix(prefix.id, body) : await createPrefix(body));
    } catch (e) {
      const field = place(e, PREFIX_FIELDS);
      if (field === 'cidr' && e instanceof ApiError) {
        setErrors({ cidr: t(e.code === 'duplicate' ? 'ipam.cidrTaken' : 'ipam.cidrFormat') });
      } else if (field) {
        setErrors({ [field]: saveError(e, t).message });
      } else {
        setFormError(saveError(e, t).message);
      }
      setBusy(false);
    }
  };

  const ready = cidr.trim() !== '';
  return (
    <Modal
      title={prefix ? t('ipam.editPrefix') : t('ipam.newPrefix')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={ready}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={prefix ? t('actions.save') : t('actions.register')}
        />
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (ready && !busy) void submit();
        }}
      >
        <Fields>
          <Field label={t('ipam.cidr')} error={errors.cidr}>
            <input
              className="field mono"
              value={cidr}
              placeholder={within ? within.cidr : '192.0.2.0/24'}
              onChange={(e) => setCidr(e.target.value)}
            />
          </Field>
          <Field label={t('ipam.site')} error={errors.site_id}>
            <select className="field" value={site} onChange={(e) => setSite(e.target.value)}>
              <option value="">—</option>
              {sites.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.site_code ? `${s.site_code} · ${s.name}` : s.name}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t('ipam.status')}>
            <select className="field" value={status} onChange={(e) => setStatus(e.target.value as PrefixStatus)}>
              {PREFIX_STATUSES.map((s) => (
                <option key={s} value={s}>
                  {t(`ipam.prefixStatus.${s}`)}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t('ipam.description')} error={errors.description}>
            <input
              className="field"
              value={description}
              maxLength={500}
              onChange={(e) => setDescription(e.target.value)}
            />
          </Field>
          <Field label={t('ipam.vrf')} error={errors.vrf}>
            <input className="field mono" value={vrf} maxLength={64} onChange={(e) => setVrf(e.target.value)} />
          </Field>
          <FormError error={formError} />
        </Fields>
      </form>
    </Modal>
  );
}

const ADDRESS_FIELDS = ['address', 'dns_name', 'description'] as const;
type AddressField = (typeof ADDRESS_FIELDS)[number];

export function AddressModal({
  address,
  within,
  onClose,
  onSaved,
}: {
  address?: IpAddress;
  /** The prefix it goes in: its VRF, and its length for an address typed without one. */
  within: Prefix;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const length = within.cidr.split('/')[1];
  const [value, setValue] = useState(address ? `${address.address}/${address.prefix_length}` : '');
  const [dns, setDns] = useState(address?.dns_name ?? '');
  const [status, setStatus] = useState<AddressStatus>(address?.status ?? 'active');
  const [description, setDescription] = useState(address?.description ?? '');
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<Partial<Record<AddressField, string>>>({});
  const [formError, setFormError] = useState<string | null>(null);

  const submit = async () => {
    setBusy(true);
    setErrors({});
    setFormError(null);
    const typed = value.trim();
    const body = {
      // An address typed alone takes the prefix's length.
      address: typed.includes('/') ? typed : `${typed}/${length}`,
      vrf: address ? address.vrf : within.vrf,
      status,
      dns_name: dns.trim() || null,
      description: description.trim() || null,
    };
    try {
      if (address) await updateAddress(address.id, body);
      else await createAddress(body);
      onSaved();
    } catch (e) {
      const field = place(e, ADDRESS_FIELDS);
      if (field === 'address' && e instanceof ApiError) {
        setErrors({ address: t(e.code === 'duplicate' ? 'ipam.addressTaken' : 'ipam.addressFormat') });
      } else if (field) {
        setErrors({ [field]: saveError(e, t).message });
      } else {
        setFormError(saveError(e, t).message);
      }
      setBusy(false);
    }
  };

  const ready = value.trim() !== '';
  return (
    <Modal
      title={address ? t('ipam.editAddress') : t('ipam.newAddress')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={ready}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={address ? t('actions.save') : t('actions.register')}
        />
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (ready && !busy) void submit();
        }}
      >
        <Fields>
          <Field label={t('ipam.address')} error={errors.address}>
            <input
              className="field mono"
              value={value}
              placeholder={`${within.cidr.split('/')[0]}/${length}`}
              onChange={(e) => setValue(e.target.value)}
            />
          </Field>
          <Field label={t('ipam.dnsName')} error={errors.dns_name}>
            <input className="field mono" value={dns} maxLength={255} onChange={(e) => setDns(e.target.value)} />
          </Field>
          <Field label={t('ipam.status')}>
            <select className="field" value={status} onChange={(e) => setStatus(e.target.value as AddressStatus)}>
              {ADDRESS_STATUSES.map((s) => (
                <option key={s} value={s}>
                  {t(`ipam.addressStatus.${s}`)}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t('ipam.description')} error={errors.description}>
            <input
              className="field"
              value={description}
              maxLength={500}
              onChange={(e) => setDescription(e.target.value)}
            />
          </Field>
          <FormError error={formError} />
        </Fields>
      </form>
    </Modal>
  );
}

/** Confirm removing a prefix or an address. The one sentence is the consequence. */
export function DeleteRecordModal({
  what,
  id,
  name,
  onClose,
  onDeleted,
}: {
  what: 'prefix' | 'address';
  id: string;
  name: string;
  onClose: () => void;
  onDeleted: () => void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      await (what === 'prefix' ? deletePrefix(id) : deleteAddress(id));
      onDeleted();
    } catch (e) {
      setError(saveError(e, t).message);
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('ipam.deleteTitle', { name })}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={t('actions.delete')}
          variant="danger"
        />
      }
    >
      <Fields>
        <p>{t(what === 'prefix' ? 'ipam.deletePrefixConsequence' : 'ipam.deleteAddressConsequence')}</p>
        <FormError error={error} />
      </Fields>
    </Modal>
  );
}
