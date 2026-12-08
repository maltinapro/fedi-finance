import { defineConfig } from '@playwright/test'
import base from './playwright.config.ts'

// `npm run screenshots`: widths x languages x themes x pages into `screenshots/` (not committed).
export default defineConfig({
  ...base,
  testMatch: '**/*.shot.ts',
  retries: 0,
  reporter: 'list',
})
