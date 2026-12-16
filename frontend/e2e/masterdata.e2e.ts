import { expect, test } from '@playwright/test'
import { deferSetup, loginAs, setPreferences } from './login.ts'

test.describe('master data pages', () => {
  test.beforeEach(async ({ page }) => {
    await setPreferences(page, { lang: 'en', theme: 'light' })
    await deferSetup(page)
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

  test('the owner reaches the links to partner instances', async ({ page }) => {
    await loginAs(page, 'owner', '/partners')
    await page.getByRole('tab', { name: /^Links/ }).click()
    await expect(page).toHaveURL(/tab=links$/)
    await expect(page.getByRole('button', { name: 'Send request' })).toBeVisible()
  })

  test('the reader does not get the links tab', async ({ page }) => {
    await loginAs(page, 'reader', '/partners')
    await expect(page.getByRole('tab', { name: 'Customers' })).toBeVisible()
    await expect(page.getByRole('tab', { name: /^Links/ })).toHaveCount(0)
  })

  test('the company page is linked from More and shows the form', async ({ page }) => {
    await loginAs(page, 'owner', '/more')
    await page.getByRole('link', { name: 'Company & appearance' }).click()
    await expect(page).toHaveURL(/\/more\/company$/)
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Company & appearance')
    await expect(page.getByRole('button', { name: 'Save' })).toBeVisible()
  })

  test('the owner opens the setup wizard and can set it up later', async ({ page }) => {
    await loginAs(page, 'owner', '/setup')
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Setup')
    await expect(page.getByRole('navigation', { name: 'Setup progress' })).toBeVisible()
    await expect(page.getByText(/Step \d of 5/)).toBeVisible()
    await page.getByRole('link', { name: 'Set up later' }).click()
    await expect(page).toHaveURL(/\/$/)
    await expect(page.getByRole('heading', { level: 1 })).toContainText('Welcome')
  })

  test('the setup wizard explains the missing permission to a reader', async ({ page }) => {
    await loginAs(page, 'reader', '/setup')
    await expect(page.getByRole('heading', { name: 'Setup by the owner' })).toBeVisible()
    await expect(page.locator('form')).toHaveCount(0)
  })
})
