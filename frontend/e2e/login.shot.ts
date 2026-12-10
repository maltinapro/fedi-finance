import { test } from '@playwright/test'
import { setPreferences } from './login.ts'

// Rauthy's login page with the FediFinance branding (E22-08): languages x themes x widths, signed out.
const WIDTHS = [390, 1440]
const LANGS = ['de', 'en'] as const
const THEMES = ['light', 'dark'] as const

for (const lang of LANGS) {
  for (const theme of THEMES) {
    for (const width of WIDTHS) {
      test(`login ${lang} ${theme} ${width}`, async ({ page }) => {
        // The app hands its language to Rauthy (cookie `locale`); Rauthy follows the colour scheme of the system.
        await setPreferences(page, { lang, theme })
        await page.emulateMedia({ colorScheme: theme })
        await page.setViewportSize({ width, height: 900 })
        await page.goto('/')
        await page.locator('input[name="email"]').waitFor()
        await page.locator('.public-card .logo img').waitFor()
        await page.evaluate(() => document.fonts.ready)
        await page.screenshot({ path: `screenshots/login/${lang}-${theme}-${width}.png` })
      })
    }
  }
}
