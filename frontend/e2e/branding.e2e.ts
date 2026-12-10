import { expect, test } from '@playwright/test'
import { loginAs, setPreferences } from './login.ts'

// Login branding (E22-08): Rauthy's pages carry the FediFinance stylesheet and follow the language of the app.
test.describe('login branding', () => {
  for (const [lang, divider] of [
    ['de', 'oder einloggen mit'],
    ['en', 'or login with'],
  ] as const) {
    test(`the login page is branded and in the app language (${lang})`, async ({ page }) => {
      await setPreferences(page, { lang, theme: 'light' })
      await page.goto('/')
      await expect(page.locator('input[name="email"]')).toBeVisible()
      await expect(page.locator('link[href="/auth/branding/login.css"]')).toHaveCount(1)
      await expect(page.locator('html')).toHaveAttribute('lang', new RegExp(`^${lang}`))
      await expect(page.getByText(divider)).toBeVisible()
      // The logo sticker in the background
      const sticker = await page
        .locator('main.public-page')
        .evaluate((main) => getComputedStyle(main, '::before').backgroundImage)
      expect(sticker).toContain('/auth/branding/logo.svg')
    })
  }

  test('the menu links to the account page of Rauthy', async ({ page }) => {
    await setPreferences(page, { lang: 'en', theme: 'light' })
    await loginAs(page, 'reader')
    await page.getByLabel('More options').click()
    await page.getByRole('link', { name: 'My account' }).click()
    await expect(page).toHaveURL(/\/auth\/v1\/account/)
    await expect(page.locator('link[href="/auth/branding/login.css"]')).toHaveCount(1)
  })
})
