// SPDX-License-Identifier: AGPL-3.0-only
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';
import { version } from './package.json';

// The dev server proxies `/api` and `/mcp` to census-core so the typed client uses relative URLs.
// Ports 5180 / 8180 keep clear of Yagra's 5173 / 8080 on the same machine.
export default defineConfig({
  plugins: [react()],
  define: {
    __APP_VERSION__: JSON.stringify(version),
  },
  server: {
    port: 5180,
    strictPort: true,
    proxy: {
      '/api': { target: 'http://localhost:8180', changeOrigin: true },
      '/mcp': { target: 'http://localhost:8180', changeOrigin: true },
      '/readyz': { target: 'http://localhost:8180', changeOrigin: true },
    },
  },
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts'],
  },
});
