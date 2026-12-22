// SPDX-License-Identifier: AGPL-3.0-only
// Settings (ADR-022): the settings of Census itself, never the ledger. Its sub-menu has two
// groups, System and Access, each page at `/settings/<part>`. A page the person may not open is
// not in the menu; opening its address shows that it is closed to them.

import { Fragment, useEffect, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Navigate, NavLink, useParams } from 'react-router-dom';
import { Chip } from '../../components/ui/Chip';
import { EmptyState } from '../../components/ui/EmptyState';
import { Page } from '../../components/ui/Page';
import { PageHeader } from '../../components/ui/PageHeader';
import { useSession } from '../../components/shell/sessionContext';
import { rememberSettingsPage, SETTINGS, SETTINGS_PAGES, settingsLanding } from '../../settingsNav';
import type { Privilege } from '../../services/api';
import { ApiTokensPart, AuditPart, AuthenticationPart, RolesPart, UsersPart } from './AccessParts';
import {
  AboutPart,
  ExportPart,
  FieldsPart,
  HealthPart,
  IntakePart,
  OutboundPart,
  UpgradePart,
} from './SystemParts';
import './Settings.css';
import '../../components/ui/SubNav.css';

/** What each page needs to change anything, for the "View only" chip. */
const WRITE: Record<string, Privilege | null> = {
  health: null,
  intake: 'manage_settings',
  fields: 'manage_settings',
  outbound: 'manage_settings',
  export: null,
  upgrade: 'manage_access',
  about: null,
  users: 'manage_access',
  roles: null,
  authentication: 'manage_access',
  'api-tokens': 'manage_access',
  audit: null,
};

const PARTS: Record<string, () => ReactNode> = {
  health: () => <HealthPart />,
  intake: () => <IntakePart />,
  fields: () => <FieldsPart />,
  outbound: () => <OutboundPart />,
  export: () => <ExportPart />,
  upgrade: () => <UpgradePart />,
  about: () => <AboutPart />,
  users: () => <UsersPart />,
  roles: () => <RolesPart />,
  authentication: () => <AuthenticationPart />,
  'api-tokens': () => <ApiTokensPart />,
  audit: () => <AuditPart />,
};

export function SettingsIndex() {
  const { can } = useSession();
  return <Navigate to={settingsLanding(can)} replace />;
}

export function SettingsPage() {
  const { t } = useTranslation();
  const { part = '' } = useParams();
  const { can } = useSession();
  const page = SETTINGS_PAGES.find((p) => p.part === part);
  useEffect(() => {
    if (page && can(page.read)) rememberSettingsPage(page.part);
  }, [page, can]);

  if (!page) return <Navigate to="/settings" replace />;
  const write = WRITE[page.part];
  const viewOnly = write !== null && !can(write);

  return (
    <Page layout="sections">
      <PageHeader
        title={t(page.labelKey)}
        trail={[{ label: t('nav.settings'), to: '/settings' }]}
        actions={viewOnly && can(page.read) ? <Chip>{t('settings.viewOnly')}</Chip> : undefined}
      />
      <div className="subnav-layout">
        <nav className="settings-nav" aria-label={t('nav.settings')}>
          {SETTINGS.map((g) => {
            const pages = g.pages.filter((p) => can(p.read));
            if (pages.length === 0) return null;
            return (
              <Fragment key={g.labelKey}>
                <div className="settings-nav-group">{t(g.labelKey)}</div>
                {pages.map((p) => (
                  <NavLink
                    key={p.part}
                    to={p.path}
                    className="subnav-item"
                    aria-current={p.part === page.part ? 'page' : undefined}
                  >
                    {t(p.labelKey)}
                  </NavLink>
                ))}
              </Fragment>
            );
          })}
        </nav>
        <div className="subnav-body">
          {can(page.read) ? PARTS[page.part]() : <EmptyState text={t('settings.closed')} />}
        </div>
      </div>
    </Page>
  );
}
