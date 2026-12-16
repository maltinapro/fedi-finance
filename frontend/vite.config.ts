import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'

// `npm run dev:partner` starts a second dev server for the second API instance (`make run-partner`, docs/federation.md).
const partner = process.env.DEV_INSTANCE === 'partner'

export default defineConfig({
  plugins: [react()],
  server: {
    port: partner ? 5174 : 5173,
    strictPort: partner,
    // Same origin as the app, so the browser needs no CORS for the API (the API listens on `make run`).
    proxy: {
      '/api': partner ? 'http://localhost:8090' : 'http://localhost:8080',
    },
  },
  test: {
    environment: 'node',
    // Playwright specs (`*.e2e.ts`, `*.shot.ts`) run with `npm run e2e` / `npm run screenshots`.
    exclude: ['e2e/**', 'node_modules/**', 'dist/**'],
  },
})
