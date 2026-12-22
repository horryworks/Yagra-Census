// SPDX-License-Identifier: AGPL-3.0-only
import { BrowserRouter, Navigate, Route, Routes, useSearchParams } from 'react-router-dom';
import { AppShell } from './components/shell/AppShell';
import { AddressesPage } from './pages/AddressesPage';
import { CloudPage } from './pages/CloudPage';
import { LicencesPage } from './pages/LicencesPage';
import { NotYetPage } from './pages/NotYetPage';
import { SessionGate } from './components/shell/Session';
import { CiDetailPage } from './pages/CiDetailPage';
import { CisPage } from './pages/CisPage';
import { ContractDetailPage } from './pages/ContractDetailPage';
import { ContractsPage } from './pages/ContractsPage';
import { HomePage } from './pages/HomePage';
import { NetworkPage } from './pages/NetworkPage';
import { PeoplePage } from './pages/PeoplePage';
import { PlacesPage } from './pages/PlacesPage';
import { RenewalsPage } from './pages/RenewalsPage';
import { ReviewPage } from './pages/ReviewPage';
import { ServicesPage } from './pages/ServicesPage';
import { SettingsIndex, SettingsPage } from './pages/settings/SettingsPage';
import { SignInPage, SsoCallbackPage } from './pages/SignInPage';
import { SourcesPage } from './pages/SourcesPage';
import { TeamsPage } from './pages/TeamsPage';
import { VendorsPage } from './pages/VendorsPage';

/** `/settings`: Teams and Vendors lived here until 2026-12-19 (ADR-016), and old links with
 *  `?part=` still land on them. Otherwise it is Settings (ADR-022). */
function SettingsRoot() {
  const [params] = useSearchParams();
  const part = params.get('part');
  if (part === 'vendors') return <Navigate to="/vendors" replace />;
  if (part === 'teams') return <Navigate to="/teams" replace />;
  return <SettingsIndex />;
}

/** The SSO round trip comes back here, signed in or not. */
function SignedOut({ onSignedIn }: { onSignedIn: () => void }) {
  return window.location.pathname === '/sign-in/callback' ? (
    <SsoCallbackPage onSignedIn={onSignedIn} />
  ) : (
    <SignInPage onSignedIn={onSignedIn} />
  );
}

export function App() {
  return (
    <BrowserRouter>
      <SessionGate signedOut={(onSignedIn) => <SignedOut onSignedIn={onSignedIn} />}>
        <SignedIn />
      </SessionGate>
    </BrowserRouter>
  );
}

function SignedIn() {
  return (
    <Routes>
      <Route path="sign-in/callback" element={<Navigate to="/" replace />} />
      <Route element={<AppShell />}>
        <Route index element={<HomePage />} />
        {/* "All items": where the top bar's search lands (ADR-023). */}
        <Route path="cis" element={<CisPage />} />
        <Route path="cis/:id" element={<CiDetailPage />} />
        <Route path="devices" element={<Navigate to="/devices/network" replace />} />
        <Route path="devices/network" element={<CisPage key="network_device" kind="network_device" />} />
        <Route path="devices/stacks" element={<CisPage key="device_stack" kind="device_stack" />} />
        <Route path="devices/servers" element={<CisPage key="server" kind="server" />} />
        <Route path="devices/vms" element={<CisPage key="vm" kind="vm" />} />
        <Route path="devices/pcs" element={<CisPage key="pc" kind="pc" />} />
        <Route path="cloud" element={<Navigate to="/cloud/aws" replace />} />
        <Route path="cloud/aws" element={<CloudPage key="aws" provider="aws" />} />
        <Route path="cloud/gcp" element={<CloudPage key="gcp" provider="gcp" />} />
        <Route path="cloud/azure" element={<CloudPage key="azure" provider="azure" />} />
        <Route path="cloud/huawei" element={<CloudPage key="huawei" provider="huawei" />} />
        <Route path="circuits" element={<CisPage key="circuit" kind="circuit" />} />
        <Route path="certificates" element={<CisPage key="certificate" kind="certificate" />} />
        <Route path="certificates/domains" element={<CisPage key="domain" kind="domain" />} />
        <Route path="certificates/hostnames" element={<CisPage key="hostname" kind="hostname" />} />
        <Route path="services" element={<ServicesPage />} />
        <Route path="sites" element={<PlacesPage />} />
        {/* The screen was called Places until 2026-12-19; old links still land on it. */}
        <Route path="places" element={<Navigate to="/sites" replace />} />
        {/* IPAM was called Network until 2026-12-21 (ADR-023); old links still land on it. */}
        <Route path="network" element={<Navigate to="/ipam/prefixes" replace />} />
        <Route path="ipam" element={<Navigate to="/ipam/prefixes" replace />} />
        <Route path="ipam/prefixes" element={<NetworkPage />} />
        <Route path="ipam/addresses" element={<AddressesPage />} />
        <Route path="ipam/vlans" element={<NotYetPage titleKey="nav.items.vlans" textKey="notYet.vlans" />} />
        <Route path="contracts" element={<ContractsPage />} />
        <Route path="contracts/licences" element={<LicencesPage />} />
        <Route path="contracts/costs" element={<NotYetPage titleKey="nav.items.costs" textKey="notYet.costs" />} />
        <Route path="contracts/:id" element={<ContractDetailPage />} />
        <Route path="review" element={<ReviewPage key="queue" />} />
        <Route path="review/unclassified" element={<ReviewPage key="unclassified" part="unclassified" />} />
        <Route path="review/retire" element={<ReviewPage key="retire" part="retire_candidate" />} />
        <Route path="renewals" element={<RenewalsPage />} />
        <Route path="sources" element={<SourcesPage />} />
        <Route path="teams" element={<TeamsPage />} />
        <Route path="people" element={<PeoplePage />} />
        <Route path="vendors" element={<VendorsPage />} />
        <Route path="settings" element={<SettingsRoot />} />
        <Route path="settings/:part" element={<SettingsPage />} />
      </Route>
    </Routes>
  );
}
