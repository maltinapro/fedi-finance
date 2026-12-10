import { expect, test, type Page } from '@playwright/test'
import { setPreferences } from './login.ts'
import { PASSWORD } from './users.ts'

// SSO through an external OIDC provider (E22-09, docs/identity.md §5): the dev stack connects a second Rauthy
// (`rauthy-partner`, http://partner.localhost:8082) as provider "company-sso"; its group `finance` maps to the role
// `accountant`, every other group to nothing. `make dev-check-idp` runs only this file.

/** App -> Rauthy -> "company-sso" -> partner login; returns the answer of `GET /api/v1/me` once the app is back. */
async function loginWithCompanySso(
  page: Page,
  user: string,
): Promise<{ status: number; roles: string[] }> {
  await setPreferences(page, { lang: 'en', theme: 'light' })
  await page.goto('/')
  await page.getByRole('button', { name: /company-sso/ }).click()
  await expect(page).toHaveURL(/^http:\/\/partner\.localhost:8082\//)
  await page.locator('input[name="email"]').fill(`${user}@partner.localhost`)
  await page.locator('button[type="submit"]').click()
  await page.locator('input[name="password"]').fill(PASSWORD)
  const me = page.waitForResponse((response) => response.url().endsWith('/api/v1/me'))
  await page.locator('button[type="submit"]').click()
  const response = await me
  const body = (await response.json().catch(() => ({}))) as { roles?: string[] }
  return { status: response.status(), roles: body.roles ?? [] }
}

test.describe('SSO through an external OIDC provider', () => {
  test('group finance becomes the role accountant', async ({ page }) => {
    const me = await loginWithCompanySso(page, 'partner.finance')
    expect(me.status).toBe(200)
    expect(me.roles).toContain('accountant')
    await expect(page.locator('.shell-header')).toBeVisible()
    await page.getByLabel('More options').click()
    await expect(page.getByText('Roles: Accountant')).toBeVisible()
  })

  test('another group gives no role', async ({ page }) => {
    const me = await loginWithCompanySso(page, 'partner.other')
    expect(me.status).toBe(200)
    expect(me.roles.filter((role) => role !== 'offline_access')).toEqual([])
  })
})
