import { expect, type Page } from '@playwright/test'
import { PASSWORD, type DevUser } from './users.ts'

/** Signs in through the Rauthy login form (e-mail + password) and waits until the app shell is shown. */
export async function loginAs(page: Page, user: DevUser, target = '/'): Promise<void> {
  await page.goto(target)
  await page.locator('input[name="email"]').fill(`${user}@dev.localhost`)
  // Rauthy asks for the e-mail first and reveals the password field afterwards.
  await page.locator('button[type="submit"]').click()
  await page.locator('input[name="password"]').fill(PASSWORD)
  await page.locator('button[type="submit"]').click()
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

/**
 * Suppresses the redirect of the owner to the setup wizard (E04-02) as "Später einrichten" does, so tests that
 * expect the start page do not depend on whether the dev company is set up already.
 */
export async function deferSetup(page: Page): Promise<void> {
  await page.addInitScript(() => sessionStorage.setItem('fedifinance.setup.deferred', '1'))
}
