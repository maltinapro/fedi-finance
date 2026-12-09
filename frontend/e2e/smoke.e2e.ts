import { expect, test } from '@playwright/test'
import { deferSetup, loginAs, setPreferences } from './login.ts'

// Each test signs in on its own: the point is the real Keycloak round trip (code + PKCE) and `GET /api/v1/me`.
test.describe('login smoke test', () => {
  test.beforeEach(async ({ page }) => {
    await setPreferences(page, { lang: 'en', theme: 'light' })
    await deferSetup(page)
  })

  test('owner signs in, sees every module, and signs out', async ({ page }) => {
    await loginAs(page, 'owner')
    await expect(page.getByRole('heading', { level: 1 })).toContainText('Welcome')
    const nav = page.getByRole('navigation', { name: 'Main navigation' })
    for (const name of ['Home', 'Documents', 'Partners', 'Accounting', 'More']) {
      await expect(nav.getByRole('link', { name })).toBeVisible()
    }

    await page.getByLabel('More options').click()
    await expect(page.getByText('Signed in as')).toBeVisible()
    await page.getByRole('button', { name: 'Sign out' }).click()
    await expect(page).toHaveURL(/\/signed-out$/)
  })

  test('the session survives a reload (silent sign-in through the SSO cookie)', async ({
    page,
  }) => {
    await loginAs(page, 'owner')
    await page.reload()
    await expect(page.locator('.shell-header')).toBeVisible()
  })

  test('a deep link returns to the requested page after login', async ({ page }) => {
    await loginAs(page, 'owner', '/partners')
    await expect(page).toHaveURL(/\/partners$/)
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Partners')
  })

  test('navigation depends on the role', async ({ page }) => {
    await loginAs(page, 'reader')
    const nav = page.getByRole('navigation', { name: 'Main navigation' })
    await expect(nav.getByRole('link', { name: 'Home' })).toBeVisible()
    await expect(nav.getByRole('link', { name: 'Documents' })).toBeVisible()
    await page.getByRole('link', { name: 'More' }).click()
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('More')
    await expect(page.getByText('Users & roles')).toHaveCount(0)
  })

  test('the owner may manage users', async ({ page }) => {
    await loginAs(page, 'owner', '/more')
    await expect(page.getByText('Users & roles')).toBeVisible()
  })

  test('language and theme can be switched', async ({ page }) => {
    await loginAs(page, 'owner')
    await page.getByLabel('More options').click()
    await page.getByRole('button', { name: 'Dark' }).click()
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
    await page.getByRole('button', { name: 'Deutsch' }).click()
    await expect(page.getByRole('navigation', { name: 'Hauptnavigation' })).toBeVisible()
  })
})
