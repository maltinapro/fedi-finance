import { expect, type Page } from '@playwright/test'
import { PASSWORD, type DevUser } from './users.ts'

/** Signs in through the Keycloak login form and waits until the app shell is shown. */
export async function loginAs(page: Page, user: DevUser, target = '/'): Promise<void> {
  await page.goto(target)
  await page.locator('#username').fill(user)
  await page.locator('#password').fill(PASSWORD)
  await page.locator('#kc-login').click()
  await expect(page.locator('.shell-header')).toBeVisible()
}

/** Fixes language and theme before the app starts (both are persisted in localStorage). */
export async function setPreferences(
  page: Page,
  { lang, theme }: { lang: 'de' | 'en'; theme: 'light' | 'dark' },
): Promise<void> {
  await page.addInitScript(
    ([l, t]) => {
      localStorage.setItem('fedifinance.lang', l)
      localStorage.setItem('fedifinance.theme', t)
    },
    [lang, theme],
  )
}
