// SPDX-License-Identifier: AGPL-3.0-only
import { BrowserRouter, Navigate, Route, Routes, useSearchParams } from 'react-router-dom';
import { AppShell } from './components/shell/AppShell';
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
        <Route path="cis" element={<CisPage />} />
        <Route path="cis/:id" element={<CiDetailPage />} />
        <Route path="services" element={<ServicesPage />} />
        <Route path="sites" element={<PlacesPage />} />
        {/* The screen was called Places until 2026-12-19; old links still land on it. */}
        <Route path="places" element={<Navigate to="/sites" replace />} />
        <Route path="network" element={<NetworkPage />} />
        <Route path="contracts" element={<ContractsPage />} />
        <Route path="contracts/:id" element={<ContractDetailPage />} />
        <Route path="review" element={<ReviewPage />} />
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
