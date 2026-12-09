import { expect, test } from '@playwright/test'
import { deferSetup, setPreferences } from './login.ts'
import { OWNER_STATE } from './users.ts'

const WIDTHS = [320, 390, 768, 839, 840, 1024, 1440]
const PATHS = [
  '/',
  '/documents',
  '/partners',
  '/accounting',
  '/more',
  '/more/company',
  '/setup',
  '/dev/catalog',
]

test.use({ storageState: OWNER_STATE })

// design.md 5: nothing in the header or navigation wraps between 320 and 1440 px, and the page never scrolls sideways.
for (const width of WIDTHS) {
  test(`no overflow or wrapping at ${width} px`, async ({ page }) => {
    await setPreferences(page, { lang: 'de', theme: 'light' })
    await deferSetup(page)
    await page.setViewportSize({ width, height: 800 })
    for (const path of PATHS) {
      await page.goto(path)
      await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
      if (path === '/more/company' || path === '/setup')
        await expect(page.locator('.form-set').first()).toBeVisible()
      const metrics = await page.evaluate(() => {
        const header = document.querySelector('.shell-header')!.getBoundingClientRect()
        return {
          scrollWidth: document.documentElement.scrollWidth,
          clientWidth: document.documentElement.clientWidth,
          headerHeight: header.height,
          // The fixed bottom bar does not widen the document, so check that every tab is inside the viewport.
          navRight: Math.max(
            ...[...document.querySelectorAll('.shell-nav a')].map(
              (a) => a.getBoundingClientRect().right,
            ),
          ),
        }
      })
      expect(metrics.scrollWidth, `horizontal scroll on ${path}`).toBeLessThanOrEqual(
        metrics.clientWidth,
      )
      expect(metrics.navRight, `navigation cut off on ${path}`).toBeLessThanOrEqual(
        metrics.clientWidth,
      )
      expect(metrics.headerHeight, `header wraps on ${path}`).toBeLessThanOrEqual(64)
    }
  })
}

for (const lang of ['de', 'en'] as const) {
  for (const width of [320, 390]) {
    test(`company form fits at ${width} px in ${lang}`, async ({ page }) => {
      await setPreferences(page, { lang, theme: 'light' })
      await page.setViewportSize({ width, height: 800 })
      await page.goto('/more/company')
      await expect(page.locator('.form-set')).toBeVisible()
      await expect(page.locator('.feature-list')).toBeVisible()

      const metrics = await page.evaluate(() => ({
        scrollWidth: document.documentElement.scrollWidth,
        clientWidth: document.documentElement.clientWidth,
        menuRight: document.querySelector('.shell-header .ui-menu')!.getBoundingClientRect().right,
        formRight: document.querySelector('.form-set')!.getBoundingClientRect().right,
      }))
      expect(metrics.scrollWidth).toBeLessThanOrEqual(metrics.clientWidth)
      expect(metrics.menuRight).toBeLessThanOrEqual(metrics.clientWidth)
      expect(metrics.formRight).toBeLessThanOrEqual(metrics.clientWidth)
    })
  }
}
