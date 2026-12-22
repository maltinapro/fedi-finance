import { test } from '@playwright/test'
import { deferSetup, setPreferences } from './login.ts'
import { OWNER_STATE } from './users.ts'

// Screenshot matrix of design.md 5 (as in PDFCraft): widths x languages x themes for every page, signed in as `owner`.
const WIDTHS = [320, 390, 768, 1440]
const LANGS = ['de', 'en'] as const
const THEMES = ['light', 'dark'] as const
const PAGES = {
  home: '/',
  documents: '/documents',
  partners: '/partners',
  links: '/partners?tab=links',
  accounting: '/accounting',
  journal: '/accounting?tab=journal',
  rules: '/accounting?tab=rules',
  more: '/more',
  company: '/more/company',
  setup: '/setup',
  catalog: '/dev/catalog',
  'not-found': '/does-not-exist',
}

test.use({ storageState: OWNER_STATE })

for (const lang of LANGS) {
  for (const theme of THEMES) {
    for (const width of WIDTHS) {
      test(`${lang} ${theme} ${width}`, async ({ page }) => {
        await setPreferences(page, { lang, theme })
        await deferSetup(page)
        await page.setViewportSize({ width, height: 900 })
        for (const [name, path] of Object.entries(PAGES)) {
          await page.goto(path)
          await page.locator('.shell-main > *').first().waitFor()
          await page.evaluate(() => document.fonts.ready)
          await page.screenshot({
            path: `screenshots/${lang}-${theme}-${width}/${name}.png`,
            fullPage: true,
          })
        }
      })
    }
  }
}
