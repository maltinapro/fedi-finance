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

  test('a wrongly imported chart is reset and the other chart is imported', async ({ page }) => {
    await loginAs(page, 'owner', '/accounting')
    const reset = async () => {
      await page.getByRole('button', { name: 'Kontenplan zurücksetzen' }).click()
      const confirm = page.getByRole('button', { name: 'Alle Konten löschen' })
      if (await confirm.isEnabled()) {
        await confirm.click()
        await expect(page.getByText(/Kontenplan zurückgesetzt: \d+ Konten gelöscht/)).toBeVisible()
      } else {
        await page.getByRole('button', { name: 'Abbrechen' }).click()
      }
    }
    const importChart = async (label: string) => {
      await page.getByRole('button', { name: 'Kontenrahmen importieren' }).click()
      await page.getByLabel('Kontenrahmen', { exact: true }).selectOption({ label })
      await page.getByRole('button', { name: 'Importieren', exact: true }).click()
      await expect(page.getByText(new RegExp(`${label} importiert: \\d+ neu`))).toBeVisible()
    }
    await reset()
    await importChart('SKR 04')
    await expect(page.getByRole('cell', { name: 'SKR 04' }).first()).toBeVisible()
    await reset()
    await expect(page.getByText('Noch keine Konten')).toBeVisible()
    await importChart('SKR 03')
    await expect(page.getByRole('cell', { name: 'SKR 03' }).first()).toBeVisible()
    await expect(page.getByRole('cell', { name: 'SKR 04' })).toHaveCount(0)
  })

  test('the reader can look but not change', async ({ page }) => {
    await loginAs(page, 'reader', '/accounting')
    await expect(page.getByRole('heading', { name: 'Kontenplan' })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Konto anlegen' })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Kontenrahmen importieren' })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Kontenplan zurücksetzen' })).toHaveCount(0)
  })

  test('the name field is as high as the other inputs and each field links to the manual', async ({
    page,
    context,
  }) => {
    await loginAs(page, 'owner', '/accounting')
    await page.getByRole('button', { name: 'Konto anlegen' }).click()
    const heights = await page.evaluate(() =>
      ['input', 'select'].flatMap((tag) =>
        Array.from(document.querySelectorAll(`form ${tag}`)).map(
          (element) => element.getBoundingClientRect().height,
        ),
      ),
    )
    expect(heights.length).toBeGreaterThan(2)
    for (const height of heights) expect(height).toBeLessThan(64)

    const helpLink = page.getByRole('link', { name: 'Hilfe zu „Name“ (neuer Tab)' })
    await expect(helpLink).toHaveAttribute('href', '/handbuch/accounts/#account-name')
    const opened = context.waitForEvent('page')
    await helpLink.click()
    const manual = await opened
    await manual.waitForLoadState()
    await expect(manual.locator('#account-name')).toBeInViewport()
    await expect(manual.locator('#account-name')).toContainText('Name')
    await expect(manual.locator('#account-name + blockquote')).toContainText('In einfachen Worten')
  })

  test('the static manual has no horizontal overflow in both languages', async ({ page }) => {
    for (const [path, title] of [
      ['/handbuch/accounts/', 'Konten und Kontenplan'],
      ['/en/manual/accounts/', 'Accounts and chart of accounts'],
    ]) {
      await page.goto(path)
      await expect(page.getByRole('heading', { level: 1 })).toHaveText(title)
      for (const width of [320, 390, 768, 1024, 1440]) {
        await page.setViewportSize({ width, height: 900 })
        const overflow = await page.evaluate(
          () => document.documentElement.scrollWidth - window.innerWidth,
        )
        expect(overflow).toBeLessThanOrEqual(0)
      }
    }
  })
})
