// SPDX-License-Identifier: AGPL-3.0-only
import { Outlet } from 'react-router-dom';
import { SectionTabs } from './SectionTabs';
import { Sidebar } from './Sidebar';
import { TopBar } from './TopBar';
import './AppShell.css';

export function AppShell() {
  return (
    <div className="shell">
      <Sidebar />
      <div className="shell-main">
        <TopBar />
        <SectionTabs />
        <main className="shell-content">
          <Outlet />
        </main>
      </div>
    </div>
  );
}
