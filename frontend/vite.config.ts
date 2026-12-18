import { existsSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'

// `npm run dev:partner` starts a second dev server for the second API instance (`make run-partner`, docs/federation.md).
const partner = process.env.DEV_INSTANCE === 'partner'

// The manual (`manual/{de,en}/*.md`) is built into static pages by `scripts/build-manual.mjs` (npm `predev`,
// `prebuild`, `pretest`): `handbuch/<slug>/index.html` and `en/manual/<slug>/index.html`. They are inputs of the
// multi-page build next to the app, and `npm run dev` serves them from the same server.
function manualInputs(): Record<string, string> {
  const inputs: Record<string, string> = {}
  for (const dir of ['handbuch', 'en/manual']) {
    const root = resolve(import.meta.dirname, dir)
    if (!existsSync(root)) continue
    if (existsSync(join(root, 'index.html')))
      inputs[dir.replace('/', '-')] = join(root, 'index.html')
    for (const entry of readdirSync(root, { withFileTypes: true })) {
      const page = join(root, entry.name, 'index.html')
      if (entry.isDirectory() && existsSync(page))
        inputs[`${dir.replace('/', '-')}-${entry.name}`] = page
    }
  }
  return inputs
}

export default defineConfig({
  plugins: [react()],
  build: {
    rollupOptions: {
      input: { main: resolve(import.meta.dirname, 'index.html'), ...manualInputs() },
    },
  },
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
