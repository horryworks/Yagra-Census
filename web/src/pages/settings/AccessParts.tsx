// SPDX-License-Identifier: AGPL-3.0-only
// Settings › Access (ADR-022): Users, Roles & privileges, Authentication, API tokens, Audit log.

import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Chip } from '../../components/ui/Chip';
import { DataTable } from '../../components/ui/DataTable';
import { FilteredTable } from '../../components/ui/FilteredTable';
import { EmptyState } from '../../components/ui/EmptyState';
import { Facts } from '../../components/ui/Facts';
import { Field, Fields, FormError, FormFooter } from '../../components/ui/Form';
import { Modal } from '../../components/ui/Modal';
import { MIN_PASSWORD, NewPasswordField } from '../../components/ui/NewPasswordField';
import { useCan, useSession } from '../../components/shell/sessionContext';
import { saveError } from '../../lib/ciForm';
import { copyText } from '../../lib/clipboard';
import { takeSaved } from '../../lib/settingsDraft';
import { useLoad } from './useLoad';
import { When } from './When';
import {
  addApiToken,
  addUser,
  ApiError,
  deleteApiToken,
  downloadAuditCsv,
  getAuthSettings,
  getRoles,
  listApiTokens,
  listAudit,
  listPeople,
  listUsers,
  revokeApiToken,
  saveAuthSettings,
  updateUser,
  type ApiToken,
  type AuditEntry,
  type AuditFilter,
  type AuthSettings,
  type Person,
  type Role,
  type RoleMapping,
  type RoleTable,
  type TokenAccess,
  type TokenSurface,
  TOKEN_SURFACES,
  type User,
} from '../../services/api';

const ROLES: Role[] = ['admin', 'editor', 'finance', 'viewer'];

// --- Users ---

export function UsersPart() {
  const { t } = useTranslation();
  const { me } = useSession();
  const [users, reload, problem] = useLoad(listUsers);
  const [adding, setAdding] = useState(false);
  const [resetting, setResetting] = useState<User | null>(null);
  const [error, setError] = useState<string | null>(null);
  if (problem) return problem;
  const change = (u: User, c: Parameters<typeof updateUser>[1]) => {
    setError(null);
    updateUser(u.id, c)
      .then(reload)
      .catch((e: unknown) => setError(saveError(e, t).message));
  };
  return (
    <>
      <div className="settings-foot">
        <Button type="button" variant="primary" onClick={() => setAdding(true)}>
          {t('settings.users.add')}
        </Button>
      </div>
      <FormError error={error} />
      <FilteredTable
        id="users"
        rows={users ?? []}
        rowKey={(u) => u.id}
        columns={[
          {
            key: 'name',
            header: t('settings.users.name'),
            width: 'minmax(180px, 2fr)',
            cell: (u) => (
              <>
                {u.display_name} <span className="muted">{u.username}</span>
              </>
            ),
            text: (u) => `${u.display_name} ${u.username}`,
          },
          {
            key: 'email',
            header: t('settings.users.email'),
            width: 'minmax(180px, 2fr)',
            cell: (u) => u.email ?? '—',
          },
          {
            key: 'role',
            header: t('settings.users.role'),
            width: '140px',
            cell: (u) => (
              <select
                className="field"
                aria-label={t('settings.users.roleFor', {
                  name: u.display_name,
                })}
                value={u.role}
                onChange={(e) => change(u, { role: e.target.value as Role })}
              >
                {ROLES.map((r) => (
                  <option key={r} value={r}>
                    {t(`roles.${r}`)}
                  </option>
                ))}
              </select>
            ),
            text: (u) => t(`roles.${u.role}`),
          },
          {
            key: 'auth',
            header: t('settings.users.signsInWith'),
            width: '130px',
            cell: (u) => t(`settings.users.auth.${u.auth_source}`),
          },
          {
            key: 'last',
            header: t('settings.users.lastSignIn'),
            width: '130px',
            cell: (u) =>
              u.enabled ? (
                <When at={u.last_sign_in_at} />
              ) : (
                <Chip>{t('settings.users.disabled')}</Chip>
              ),
          },
          {
            key: 'person',
            header: t('settings.users.person'),
            width: 'minmax(120px, 1fr)',
            cell: (u) => u.person_name ?? '—',
          },
          {
            key: 'actions',
            header: '',
            width: '210px',
            cell: (u) =>
              u.id === me.id ? null : (
                <>
                  {u.auth_source === 'local' && (
                    <Button type="button" variant="ghost" onClick={() => setResetting(u)}>
                      {t('settings.users.resetPassword')}
                    </Button>
                  )}
                  <Button
                    type="button"
                    variant="ghost"
                    onClick={() => change(u, { enabled: !u.enabled })}
                  >
                    {u.enabled ? t('settings.users.disable') : t('settings.users.enable')}
                  </Button>
                </>
              ),
          },
        ]}
        empty={null}
      />
      {adding && (
        <UserModal
          onClose={() => setAdding(false)}
          onSaved={() => {
            setAdding(false);
            reload();
          }}
        />
      )}
      {resetting && (
        <ResetModal
          user={resetting}
          onClose={() => setResetting(null)}
          onSaved={() => {
            setResetting(null);
            reload();
          }}
        />
      )}
    </>
  );
}

function UserModal({ onClose, onSaved }: { onClose: () => void; onSaved: () => void }) {
  const { t } = useTranslation();
  const [people, setPeople] = useState<Person[]>([]);
  const [d, setD] = useState({
    username: '',
    display_name: '',
    email: '',
    role: 'viewer' as Role,
    password: '',
    person_id: '',
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    listPeople()
      .then(setPeople)
      .catch(() => setPeople([]));
  }, []);
  const set = (k: keyof typeof d) => (v: string) => setD((x) => ({ ...x, [k]: v }));
  const ready =
    d.username.trim() !== '' && d.display_name.trim() !== '' && d.password.length >= MIN_PASSWORD;
  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      await addUser({
        username: d.username.trim(),
        display_name: d.display_name.trim(),
        email: d.email.trim() || null,
        role: d.role,
        password: d.password,
        person_id: d.person_id || null,
      });
      onSaved();
    } catch (e) {
      setError(
        e instanceof ApiError && e.code === 'duplicate'
          ? t('settings.users.taken')
          : saveError(e, t).message,
      );
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('settings.users.new')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={ready}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={t('actions.register')}
        />
      }
    >
      <Fields>
        <Field label={t('settings.users.name')}>
          <input
            className="field"
            value={d.display_name}
            onChange={(e) => set('display_name')(e.target.value)}
          />
        </Field>
        <Field label={t('settings.users.username')}>
          <input
            className="field"
            autoComplete="off"
            value={d.username}
            onChange={(e) => set('username')(e.target.value)}
          />
        </Field>
        <Field label={t('settings.users.email')}>
          <input
            className="field"
            type="email"
            value={d.email}
            onChange={(e) => set('email')(e.target.value)}
          />
        </Field>
        <Field label={t('settings.users.role')}>
          <select className="field" value={d.role} onChange={(e) => set('role')(e.target.value)}>
            {ROLES.map((r) => (
              <option key={r} value={r}>
                {t(`roles.${r}`)}
              </option>
            ))}
          </select>
        </Field>
        <NewPasswordField
          label={t('settings.users.password')}
          value={d.password}
          onChange={set('password')}
        />
        <Field label={t('settings.users.person')}>
          <select
            className="field"
            value={d.person_id}
            onChange={(e) => set('person_id')(e.target.value)}
          >
            <option value="">—</option>
            {people.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        </Field>
        <FormError error={error} />
      </Fields>
    </Modal>
  );
}

function ResetModal({
  user,
  onClose,
  onSaved,
}: {
  user: User;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async () => {
    setBusy(true);
    try {
      await updateUser(user.id, { password });
      onSaved();
    } catch (e) {
      setError(saveError(e, t).message);
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('settings.users.resetFor', { name: user.display_name })}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={password.length >= MIN_PASSWORD}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={t('settings.users.resetPassword')}
        />
      }
    >
      <Fields>
        <NewPasswordField
          label={t('settings.users.password')}
          value={password}
          onChange={setPassword}
        />
        <p className="muted">{t('settings.users.resetSignsOut')}</p>
        <FormError error={error} />
      </Fields>
    </Modal>
  );
}

// --- Roles & privileges ---

export function RolesPart() {
  const { t } = useTranslation();
  const [value, , problem] = useLoad<RoleTable>(getRoles);
  if (problem) return problem;
  if (!value) return null;
  return (
    <Card>
      <table className="settings-table">
        <thead>
          <tr>
            <th scope="col">{t('settings.roles.privilege')}</th>
            {value.roles.map((r) => (
              <th scope="col" key={r.role} className="num">
                {t(`roles.${r.role}`)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {value.privileges.map((p) => (
            <tr key={p}>
              <td>{t(`privileges.${p}`)}</td>
              {value.roles.map((r) => (
                <td key={r.role} className="num">
                  {r.privileges.includes(p) ? (
                    <span className="yes" aria-label={t('settings.roles.yes')}>
                      ✓
                    </span>
                  ) : (
                    <span className="muted" aria-label={t('settings.roles.no')}>
                      —
                    </span>
                  )}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </Card>
  );
}

// --- Authentication ---

export function AuthenticationPart() {
  const { t } = useTranslation();
  const [value, , problem] = useLoad<AuthSettings>(getAuthSettings);
  const [a, setA] = useState<AuthSettings | null>(null);
  const [secret, setSecret] = useState('');
  const [busy, setBusy] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  const [error, setError] = useState<{ part: string; text: string } | null>(null);
  useEffect(() => {
    if (value) setA(value);
  }, [value]);
  if (problem) return problem;
  if (!a) return null;
  const o = a.oidc;
  const setO = (c: Partial<AuthSettings['oidc']>) => {
    setSaved(null);
    setA({ ...a, oidc: { ...o, ...c } });
  };
  const save = async (part: string, change: Parameters<typeof saveAuthSettings>[0]) => {
    setBusy(part);
    setError(null);
    setSaved(null);
    try {
      const now = await saveAuthSettings(change);
      setA((cur) => (cur ? takeSaved(cur, now, change) : now));
      if (change.oidc) setSecret('');
      setSaved(part);
    } catch (e) {
      const known =
        e instanceof ApiError && e.field
          ? t(`settings.auth.bad.${e.field.replace(/\.\d+$/, '').replace('.', '_')}`, {
              defaultValue: '',
            })
          : '';
      setError({ part, text: known || saveError(e, t).message });
    } finally {
      setBusy(null);
    }
  };
  const foot = (part: string, onSave: () => void) => (
    <div className="settings-foot">
      {error?.part === part && (
        <span className="field-error" role="alert">
          {error.text}
        </span>
      )}
      {saved === part && <span className="settings-saved">{t('settings.saved')}</span>}
      <Button type="button" variant="primary" disabled={busy !== null} onClick={onSave}>
        {t('actions.save')}
      </Button>
    </div>
  );
  const setMap = (i: number, m: Partial<RoleMapping> | null) => {
    const map = o.role_map.slice();
    if (m === null) map.splice(i, 1);
    else map[i] = { ...map[i], ...m };
    setO({ role_map: map });
  };

  return (
    <>
      <Card
        title={t('settings.auth.sso')}
        actions={
          <label className="settings-check">
            <input
              type="checkbox"
              checked={o.enabled}
              onChange={(e) => setO({ enabled: e.target.checked })}
            />
            {t('settings.auth.ssoOn')}
          </label>
        }
      >
        <Fields>
          <Field label={t('settings.auth.issuer')}>
            <input
              className="field mono"
              placeholder="https://accounts.example.com"
              value={o.issuer}
              onChange={(e) => setO({ issuer: e.target.value })}
            />
          </Field>
          <Field label={t('settings.auth.clientId')}>
            <input
              className="field mono"
              value={o.client_id}
              onChange={(e) => setO({ client_id: e.target.value })}
            />
          </Field>
          <Field label={t('settings.auth.clientSecret')}>
            <input
              className="field"
              type="password"
              autoComplete="off"
              placeholder={o.has_client_secret ? t('settings.auth.secretSaved') : ''}
              value={secret}
              onChange={(e) => {
                setSaved(null);
                setSecret(e.target.value);
              }}
            />
          </Field>
          <Field label={t('settings.auth.redirect')}>
            <input
              className="field mono"
              placeholder={`${window.location.origin}/sign-in/callback`}
              value={o.redirect_uri}
              onChange={(e) => setO({ redirect_uri: e.target.value })}
            />
          </Field>
          <Field label={t('settings.auth.groupsClaim')}>
            <input
              className="field mono"
              value={o.groups_claim}
              onChange={(e) => setO({ groups_claim: e.target.value })}
            />
          </Field>
        </Fields>
        <table className="settings-table">
          <thead>
            <tr>
              <th scope="col">{t('settings.auth.group')}</th>
              <th scope="col">{t('settings.users.role')}</th>
              <th scope="col">
                <span className="sr-only">{t('settings.actions')}</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {o.role_map.map((m, i) => (
              <tr key={i}>
                <td>
                  <input
                    className="field mono"
                    aria-label={t('settings.auth.group')}
                    value={m.group}
                    onChange={(e) => setMap(i, { group: e.target.value })}
                  />
                </td>
                <td>
                  <select
                    className="field"
                    aria-label={t('settings.users.role')}
                    value={m.role}
                    onChange={(e) => setMap(i, { role: e.target.value as Role })}
                  >
                    {ROLES.map((r) => (
                      <option key={r} value={r}>
                        {t(`roles.${r}`)}
                      </option>
                    ))}
                  </select>
                </td>
                <td className="num">
                  <Button type="button" variant="ghost" onClick={() => setMap(i, null)}>
                    {t('actions.remove')}
                  </Button>
                </td>
              </tr>
            ))}
            <tr>
              <td>{t('settings.auth.everyoneElse')}</td>
              <td>
                <select
                  className="field"
                  aria-label={t('settings.auth.everyoneElse')}
                  value={o.default_role ?? ''}
                  onChange={(e) =>
                    setO({
                      default_role: (e.target.value || null) as Role | null,
                    })
                  }
                >
                  {ROLES.map((r) => (
                    <option key={r} value={r}>
                      {t(`roles.${r}`)}
                    </option>
                  ))}
                  <option value="">{t('settings.auth.noAccess')}</option>
                </select>
              </td>
              <td className="num">
                <Button
                  type="button"
                  variant="ghost"
                  onClick={() =>
                    setO({
                      role_map: [...o.role_map, { group: '', role: 'viewer' }],
                    })
                  }
                >
                  {t('settings.auth.addGroup')}
                </Button>
              </td>
            </tr>
          </tbody>
        </table>
        {foot(
          'sso',
          () =>
            void save('sso', {
              oidc: {
                enabled: o.enabled,
                issuer: o.issuer,
                client_id: o.client_id,
                redirect_uri: o.redirect_uri,
                groups_claim: o.groups_claim,
                role_map: o.role_map,
                default_role: o.default_role,
                ...(secret ? { client_secret: secret } : {}),
              },
            }),
        )}
      </Card>
      <Card title={t('settings.auth.local')}>
        <label className="settings-check">
          <input
            type="checkbox"
            checked={a.local_enabled}
            onChange={(e) => {
              setSaved(null);
              setA({ ...a, local_enabled: e.target.checked });
            }}
          />
          {t('settings.auth.localOn')}
        </label>
        {!a.local_enabled && <p className="muted">{t('settings.auth.adminsStill')}</p>}
        {foot('local', () => void save('local', { local_enabled: a.local_enabled }))}
      </Card>
      <Card title={t('settings.auth.sessions')}>
        <Fields>
          <Field label={t('settings.auth.signOutAfter')} unit={t('settings.auth.hoursIdle')}>
            <input
              className="field settings-days"
              inputMode="numeric"
              value={String(a.idle_hours)}
              onChange={(e) => {
                setSaved(null);
                setA({ ...a, idle_hours: Number(e.target.value) || 0 });
              }}
            />
          </Field>
        </Fields>
        {foot('sessions', () => void save('sessions', { idle_hours: a.idle_hours }))}
      </Card>
    </>
  );
}

// --- API tokens ---

export function ApiTokensPart() {
  const { t, i18n } = useTranslation();
  const [tokens, reload, problem] = useLoad(listApiTokens);
  const [adding, setAdding] = useState(false);
  const [shown, setShown] = useState<{ name: string; token: string; mcp: boolean } | null>(null);
  const tokenText = useRef<HTMLParagraphElement>(null);
  const [revoking, setRevoking] = useState<ApiToken | null>(null);
  const [error, setError] = useState<string | null>(null);
  if (problem) return problem;
  const expired = (k: ApiToken) => k.expires_at !== null && new Date(k.expires_at) <= new Date();
  const state = (k: ApiToken) =>
    k.revoked_at ? t('settings.tokens.revoked') : expired(k) ? t('settings.tokens.expired') : null;
  return (
    <>
      <div className="settings-foot">
        <Button type="button" variant="primary" onClick={() => setAdding(true)}>
          {t('settings.tokens.add')}
        </Button>
      </div>
      <FormError error={error} />
      <FilteredTable
        id="api-tokens"
        rows={tokens ?? []}
        rowKey={(k) => k.id}
        columns={[
          {
            key: 'name',
            header: t('settings.tokens.name'),
            width: 'minmax(180px, 2fr)',
            cell: (k) => k.name,
          },
          {
            key: 'access',
            header: t('settings.tokens.can'),
            width: '160px',
            cell: (k) => <Chip>{t(`settings.tokens.access.${k.access}`)}</Chip>,
            text: (k) => t(`settings.tokens.access.${k.access}`),
          },
          {
            key: 'surfaces',
            header: t('settings.tokens.usedFor'),
            width: '150px',
            cell: (k) => k.surfaces.map((s) => <Chip key={s}>{t(`settings.tokens.surfaces.${s}`)}</Chip>),
            text: (k) => k.surfaces.map((s) => t(`settings.tokens.surfaces.${s}`)).join(' '),
          },
          {
            key: 'owner',
            header: t('settings.tokens.owner'),
            width: 'minmax(120px, 1fr)',
            cell: (k) => k.owner_name,
          },
          {
            key: 'used',
            header: t('settings.tokens.lastUsed'),
            width: '130px',
            cell: (k) => <When at={k.last_used_at} />,
          },
          {
            key: 'expires',
            header: t('settings.tokens.expires'),
            width: '130px',
            cell: (k) =>
              state(k) ? (
                <Chip>{state(k)}</Chip>
              ) : k.expires_at ? (
                new Intl.DateTimeFormat(i18n.language, {
                  dateStyle: 'medium',
                }).format(new Date(k.expires_at))
              ) : (
                t('settings.tokens.never')
              ),
          },
          {
            key: 'actions',
            header: '',
            width: '120px',
            cell: (k) =>
              state(k) ? (
                <Button
                  type="button"
                  variant="ghost"
                  onClick={() => {
                    setError(null);
                    deleteApiToken(k.id)
                      .then(reload)
                      .catch((e: unknown) => setError(saveError(e, t).message));
                  }}
                >
                  {t('actions.delete')}
                </Button>
              ) : (
                <Button type="button" variant="ghost" onClick={() => setRevoking(k)}>
                  {t('settings.tokens.revoke')}
                </Button>
              ),
          },
        ]}
        empty={tokens === null ? null : <EmptyState text={t('settings.tokens.none')} />}
      />
      {adding && (
        <TokenModal
          onClose={() => setAdding(false)}
          onMade={(name, token, mcp) => {
            setAdding(false);
            setShown({ name, token, mcp });
            reload();
          }}
        />
      )}
      {shown && (
        <Modal
          title={t('settings.tokens.madeTitle', { name: shown.name })}
          onClose={() => setShown(null)}
          footer={
            <>
              <Button
                type="button"
                onClick={() => void copyText(shown.token, tokenText.current)}
              >
                {t('settings.tokens.copy')}
              </Button>
              <Button type="button" variant="primary" onClick={() => setShown(null)}>
                {t('settings.tokens.done')}
              </Button>
            </>
          }
        >
          <p className="settings-secret" ref={tokenText}>
            {shown.token}
          </p>
          <p className="muted">{t('settings.tokens.onlyOnce')}</p>
          {shown.mcp && (
            <Facts
              items={[
                {
                  key: 'mcp',
                  label: t('settings.tokens.mcpUrl'),
                  value: `${window.location.origin}/mcp`,
                },
              ]}
            />
          )}
        </Modal>
      )}
      {revoking && (
        <RevokeModal
          token={revoking}
          onClose={() => setRevoking(null)}
          onRevoked={() => {
            setRevoking(null);
            reload();
          }}
        />
      )}
    </>
  );
}

function RevokeModal({
  token,
  onClose,
  onRevoked,
}: {
  token: ApiToken;
  onClose: () => void;
  onRevoked: () => void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      await revokeApiToken(token.id);
      onRevoked();
    } catch (e) {
      setError(saveError(e, t).message);
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('settings.tokens.revokeTitle', { name: token.name })}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          onClose={onClose}
          variant="danger"
          submitLabel={t('settings.tokens.revoke')}
          onSubmit={() => void submit()}
        />
      }
    >
      <p>{t('settings.tokens.revokeWarning')}</p>
      <FormError error={error} />
    </Modal>
  );
}

function TokenModal({
  onClose,
  onMade,
}: {
  onClose: () => void;
  onMade: (name: string, token: string, mcp: boolean) => void;
}) {
  const { t } = useTranslation();
  const [name, setName] = useState('');
  const [access, setAccess] = useState<TokenAccess>('read');
  const [surfaces, setSurfaces] = useState<TokenSurface[]>(['rest']);
  const [expires, setExpires] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const made = await addApiToken({
        name: name.trim(),
        access,
        surfaces,
        expires_at: expires ? new Date(`${expires}T23:59:59`).toISOString() : null,
      });
      onMade(made.name, made.token, made.surfaces.includes('mcp'));
    } catch (e) {
      setError(saveError(e, t).message);
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('settings.tokens.new')}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={name.trim() !== '' && surfaces.length > 0}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={t('settings.tokens.create')}
        />
      }
    >
      <Fields>
        <Field label={t('settings.tokens.name')}>
          <input
            className="field"
            placeholder={t('settings.tokens.namePlaceholder')}
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
        </Field>
        <Field label={t('settings.tokens.can')}>
          <select
            className="field"
            value={access}
            onChange={(e) => setAccess(e.target.value as TokenAccess)}
          >
            <option value="read">{t('settings.tokens.access.read')}</option>
            <option value="write">{t('settings.tokens.access.write')}</option>
          </select>
        </Field>
        <fieldset className="ui-field">
          <legend className="ui-field-label">{t('settings.tokens.usedFor')}</legend>
          {TOKEN_SURFACES.map((s) => (
            <label key={s} className="settings-check">
              <input
                type="checkbox"
                checked={surfaces.includes(s)}
                onChange={(e) =>
                  setSurfaces((c) => (e.target.checked ? [...c, s] : c.filter((x) => x !== s)))
                }
              />
              {t(`settings.tokens.surfaces.${s}`)}
            </label>
          ))}
        </fieldset>
        <Field label={t('settings.tokens.expires')}>
          <input
            className="field"
            type="date"
            value={expires}
            onChange={(e) => setExpires(e.target.value)}
          />
        </Field>
        <FormError error={error} />
      </Fields>
    </Modal>
  );
}

// --- Audit log ---

const ACTIONS = ['create', 'update', 'delete', 'sign_in', 'revoke'] as const;
const RANGES = { '24h': 1, '7d': 7, '30d': 30, all: 0 } as const;

export function AuditPart() {
  const { t, i18n } = useTranslation();
  const canRead = useCan('read_audit');
  const [q, setQ] = useState('');
  const [action, setAction] = useState('');
  const [range, setRange] = useState<keyof typeof RANGES>('7d');
  const [rows, setRows] = useState<AuditEntry[] | null>(null);
  const [next, setNext] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [loadingMore, setLoadingMore] = useState(false);
  // The same, at once: two presses can come before the button is drawn disabled.
  const busy = useRef(false);
  // Counts the filters asked for: an answer to an older one is dropped.
  const asked = useRef(0);

  const filter = useCallback((): AuditFilter => {
    const days = RANGES[range];
    const since = days ? new Date(Date.now() - days * 86_400_000).toISOString() : undefined;
    return { q: q.trim() || undefined, action: action || undefined, since };
  }, [q, action, range]);

  useEffect(() => {
    if (!canRead) return;
    asked.current += 1;
    busy.current = false;
    setLoadingMore(false);
    let live = true;
    const h = setTimeout(() => {
      listAudit(filter())
        .then((r) => {
          if (!live) return;
          setRows(r.items);
          setNext(r.next);
          setFailed(false);
        })
        .catch(() => live && setFailed(true));
    }, 250);
    return () => {
      live = false;
      clearTimeout(h);
    };
  }, [filter, canRead, attempt]);

  const more = () => {
    if (!next || busy.current) return;
    busy.current = true;
    const mine = asked.current;
    setLoadingMore(true);
    listAudit({ ...filter(), before: next })
      .then((r) => {
        if (mine !== asked.current) return;
        setRows((x) => [...(x ?? []), ...r.items]);
        setNext(r.next);
        busy.current = false;
        setLoadingMore(false);
      })
      .catch(() => {
        if (mine !== asked.current) return;
        setFailed(true);
        busy.current = false;
        setLoadingMore(false);
      });
  };
  const when = new Intl.DateTimeFormat(i18n.language, {
    dateStyle: 'short',
    timeStyle: 'short',
  });
  if (failed) {
    return (
      <EmptyState
        text={t('errors.unreachable')}
        action={
          <Button
            type="button"
            onClick={() => {
              setFailed(false);
              setAttempt((n) => n + 1);
            }}
          >
            {t('actions.retry')}
          </Button>
        }
      />
    );
  }
  return (
    <>
      <div className="settings-toolbar">
        <input
          className="field"
          type="search"
          aria-label={t('settings.audit.search')}
          placeholder={t('settings.audit.search')}
          value={q}
          onChange={(e) => setQ(e.target.value)}
        />
        <select
          className="field"
          aria-label={t('settings.audit.action')}
          value={action}
          onChange={(e) => setAction(e.target.value)}
        >
          <option value="">{t('settings.audit.allActions')}</option>
          {ACTIONS.map((a) => (
            <option key={a} value={a}>
              {t(`settings.audit.actions.${a}`)}
            </option>
          ))}
        </select>
        <select
          className="field"
          aria-label={t('settings.audit.range')}
          value={range}
          onChange={(e) => setRange(e.target.value as keyof typeof RANGES)}
        >
          {Object.keys(RANGES).map((r) => (
            <option key={r} value={r}>
              {t(`settings.audit.ranges.${r}`)}
            </option>
          ))}
        </select>
        <Button
          type="button"
          onClick={() => void downloadAuditCsv(filter()).catch(() => setFailed(true))}
        >
          {t('settings.audit.exportCsv')}
        </Button>
      </div>
      <DataTable
        id="audit"
        rows={rows ?? []}
        rowKey={(e) => e.id}
        columns={[
          {
            key: 'at',
            header: t('settings.audit.time'),
            width: '150px',
            cell: (e) => when.format(new Date(e.at)),
          },
          {
            key: 'who',
            header: t('settings.audit.who'),
            width: 'minmax(160px, 1.5fr)',
            cell: (e) => e.actor,
          },
          {
            key: 'via',
            header: t('settings.audit.via'),
            width: '110px',
            cell: (e) => (e.via ? t(`settings.audit.vias.${e.via}`) : '—'),
          },
          {
            key: 'action',
            header: t('settings.audit.action'),
            width: '110px',
            cell: (e) => <Chip>{t(`settings.audit.actions.${e.action}`)}</Chip>,
          },
          {
            key: 'what',
            header: t('settings.audit.what'),
            width: 'minmax(200px, 2fr)',
            cell: (e) => (
              <>
                {t(`settings.audit.entities.${e.entity}`, {
                  defaultValue: e.entity,
                })}
                {e.label ? ` · ${e.label}` : ''}
              </>
            ),
          },
        ]}
        empty={rows === null ? null : <EmptyState text={t('settings.audit.none')} />}
      />
      {next && (
        <div className="settings-foot">
          <Button type="button" disabled={loadingMore} onClick={more}>
            {t('actions.loadMore')}
          </Button>
        </div>
      )}
    </>
  );
}
