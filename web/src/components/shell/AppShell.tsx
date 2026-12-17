// SPDX-License-Identifier: AGPL-3.0-only
import { Outlet } from 'react-router-dom';
import { TopBar } from './TopBar';
import './AppShell.css';

export function AppShell() {
  return (
    <div className="shell">
      <TopBar />
      <main className="shell-content">
        <Outlet />
      </main>
    </div>
  );
}
