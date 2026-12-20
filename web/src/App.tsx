// SPDX-License-Identifier: AGPL-3.0-only
import { useEffect } from 'react';
import { BrowserRouter, Navigate, Route, Routes, useSearchParams } from 'react-router-dom';
import { AppShell } from './components/shell/AppShell';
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
import { SourcesPage } from './pages/SourcesPage';
import { TeamsPage } from './pages/TeamsPage';
import { VendorsPage } from './pages/VendorsPage';

/** Follow the OS theme until a preference screen exists (Yagra keeps it in prefs). */
function useSystemTheme() {
  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const apply = () => {
      document.documentElement.dataset.theme = mq.matches ? 'dark' : 'light';
    };
    apply();
    mq.addEventListener('change', apply);
    return () => mq.removeEventListener('change', apply);
  }, []);
}

/** Teams and vendors lived under Settings until 2026-12-19 (ADR-016); old links still land. */
function OldSettings() {
  const [params] = useSearchParams();
  return <Navigate to={params.get('part') === 'vendors' ? '/vendors' : '/teams'} replace />;
}

export function App() {
  useSystemTheme();
  return (
    <BrowserRouter>
      <Routes>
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
          <Route path="settings" element={<OldSettings />} />
        </Route>
      </Routes>
    </BrowserRouter>
  );
}
