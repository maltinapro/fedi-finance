import { expect, test } from '@playwright/test'
import { loginAs, setPreferences } from './login.ts'

test.describe('master data pages', () => {
  test.beforeEach(async ({ page }) => {
    await setPreferences(page, { lang: 'en', theme: 'light' })
  })

  test('the owner reaches customers, suppliers and articles through the tabs', async ({ page }) => {
    await loginAs(page, 'owner', '/partners')
    const tabs = page.getByRole('tablist', { name: 'Master data' })
    for (const name of ['Customers', 'Suppliers', 'Articles']) {
      await expect(tabs.getByRole('tab', { name })).toBeVisible()
    }
    await tabs.getByRole('tab', { name: 'Articles' }).click()
    await expect(page).toHaveURL(/tab=articles$/)
    await expect(page.getByRole('button', { name: 'Add article' })).toBeVisible()
  })

  test('the company page is linked from More and shows the form', async ({ page }) => {
    await loginAs(page, 'owner', '/more')
    await page.getByRole('link', { name: 'Company & appearance' }).click()
    await expect(page).toHaveURL(/\/more\/company$/)
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Company & appearance')
    await expect(page.getByRole('button', { name: 'Save' })).toBeVisible()
  })
})
