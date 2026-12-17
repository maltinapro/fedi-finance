import { expect, test } from '@playwright/test'
import { deferSetup, loginAs, setPreferences } from './login.ts'

test.describe('chart of accounts', () => {
  test.beforeEach(async ({ page }) => {
    await setPreferences(page, { lang: 'de', theme: 'light' })
    await deferSetup(page)
  })

  test('the owner sees the chart of accounts with its tools and no horizontal overflow', async ({
    page,
  }) => {
    await loginAs(page, 'owner', '/accounting')
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Buchhaltung')
    await expect(page.getByRole('heading', { name: 'Kontenplan' })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Konto anlegen' })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Kontenrahmen importieren' })).toBeVisible()
    for (const width of [320, 390, 768, 840, 1024, 1440]) {
      await page.setViewportSize({ width, height: 900 })
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - window.innerWidth,
      )
      expect(overflow).toBeLessThanOrEqual(0)
    }
  })

  test('the reader can look but not change', async ({ page }) => {
    await loginAs(page, 'reader', '/accounting')
    await expect(page.getByRole('heading', { name: 'Kontenplan' })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Konto anlegen' })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Kontenrahmen importieren' })).toHaveCount(0)
  })
})
