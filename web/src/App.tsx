// SPDX-License-Identifier: AGPL-3.0-only
import { useEffect } from 'react';
import { BrowserRouter, Route, Routes } from 'react-router-dom';
import { AppShell } from './components/shell/AppShell';
import { CiDetailPage } from './pages/CiDetailPage';
import { CisPage } from './pages/CisPage';
import { HomePage } from './pages/HomePage';
import { PlacesPage } from './pages/PlacesPage';
import { ReviewPage } from './pages/ReviewPage';
import { ServicesPage } from './pages/ServicesPage';
import { SettingsPage } from './pages/SettingsPage';
import { SourcesPage } from './pages/SourcesPage';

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
          <Route path="places" element={<PlacesPage />} />
          <Route path="review" element={<ReviewPage />} />
          <Route path="sources" element={<SourcesPage />} />
          <Route path="settings" element={<SettingsPage />} />
        </Route>
      </Routes>
    </BrowserRouter>
  );
}
