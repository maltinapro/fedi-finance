import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'

export default defineConfig({
  plugins: [react()],
  server: {
    port: 5173,
    // Same origin as the app, so the browser needs no CORS for the API (the API listens on `make run`).
    proxy: {
      '/api': 'http://localhost:8080',
    },
  },
  test: {
    environment: 'node',
    // Playwright specs (`*.e2e.ts`, `*.shot.ts`) run with `npm run e2e` / `npm run screenshots`.
    exclude: ['e2e/**', 'node_modules/**', 'dist/**'],
  },
})
