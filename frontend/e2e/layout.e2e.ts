import { expect, test, type Page } from '@playwright/test'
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

// The feature table, the bank accounts and the version history only exist once a company is saved, and a real
// history holds long unbreakable values (the author is an ID). The tests serve such a company instead of relying on
// the contents of the dev database.
const COMPANY = {
  version: 1,
  valid_from: '2026-03-01T10:00:00Z',
  valid_to: null,
  changed_by: '4f1c2b7e-9d3a-4c58-b1a6-0e7d52f3a911',
  name: 'Acme Maschinenbau Verwaltungsgesellschaft mbH',
  legal_form: 'gmbh',
  address: { country: 'DE', city: 'Berlin' },
  currency: 'EUR',
  fiscal_year_start_month: 1,
  managing_directors: ['Ada Lovelace-Mustermann', 'Charles Babbage'],
  bank_accounts: [{ iban: 'DE02120300000000202051', bic: 'BYLADEM1001' }],
  appearance: {},
  tax: {
    tax_mode: 'regular',
    chart_of_accounts: 'skr04',
    vat_period: 'quarterly',
    onboarding_completed: true,
  },
  visibility: {},
  features: {
    bookkeeping: 'double_entry',
    charges_vat: true,
    register_details: true,
    small_business_note: true,
  },
}

const PREVIOUS = { ...COMPANY, version: 0, valid_to: COMPANY.valid_from }

async function serveCompany(page: Page) {
  await page.route('**/api/v1/company', (route) =>
    route.request().method() === 'GET' ? route.fulfill({ json: COMPANY }) : route.continue(),
  )
  await page.route('**/api/v1/company/history*', (route) =>
    route.fulfill({ json: [COMPANY, PREVIOUS] }),
  )
}

// design.md 5: nothing in the header or navigation wraps between 320 and 1440 px, and the page never scrolls sideways.
for (const width of WIDTHS) {
  test(`no overflow or wrapping at ${width} px`, async ({ page }) => {
    await setPreferences(page, { lang: 'de', theme: 'light' })
    await deferSetup(page)
    await serveCompany(page)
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
      await serveCompany(page)
      await page.setViewportSize({ width, height: 800 })
      await page.goto('/more/company')
      await expect(page.locator('.form-set')).toBeVisible()
      await expect(page.locator('.feature-list table')).toBeVisible()
      await expect(page.locator('.feature-list')).toBeVisible()

      const metrics = await page.evaluate(() => ({
        scrollWidth: document.documentElement.scrollWidth,
        clientWidth: document.documentElement.clientWidth,
        menuRight: document.querySelector('.shell-header .ui-menu')!.getBoundingClientRect().right,
        formRight: document.querySelector('.form-set')!.getBoundingClientRect().right,
        tableRight: document.querySelector('.feature-list table')!.getBoundingClientRect().right,
      }))
      expect(metrics.scrollWidth).toBeLessThanOrEqual(metrics.clientWidth)
      expect(metrics.menuRight).toBeLessThanOrEqual(metrics.clientWidth)
      expect(metrics.formRight).toBeLessThanOrEqual(metrics.clientWidth)
      expect(metrics.tableRight).toBeLessThanOrEqual(metrics.clientWidth)
    })
  }
}

// Journal and posting rules are only filled with bookings, which cannot be deleted again: serve them instead.
const POSTING = {
  id: '0b0f7f0e-6a1a-4f57-9a67-0d0c5f6b7a11',
  fiscal_year: 2026,
  period: 3,
  number: 1,
  booking_date: '2026-03-02',
  reference: 'ER-2026-0000000001',
  text: 'Miete Büroräume März',
  counterparty: 'Immobilienverwaltungsgesellschaft Schulz mbH',
  lines: [
    { account: '4210', account_name: 'Miete', side: 'debit', amount: '1000000.00' },
    { account: '1200', account_name: 'Bank', side: 'credit', amount: '1000000.00' },
  ],
  rule_followed: true,
  created_by: 'e2e',
  created_at: '2026-03-02T10:00:00Z',
}

const RULE = {
  id: '5d2c1a90-3f4e-4b8a-8c2e-9a1b2c3d4e5f',
  pattern: 'immobilienverwaltungsgesellschaft schulz',
  debit_account: '4210',
  debit_name: 'Miete',
  credit_account: '1200',
  credit_name: 'Bank',
  origin: 'learned',
  status: 'proposed',
  support: 3,
  total: 3,
  applied: 0,
  corrected: 0,
  created_by: 'system',
  created_at: '2026-03-02T10:00:00Z',
}

const pageOf = (item: unknown) => ({ items: [item], page: 1, per_page: 25, total: 1 })

for (const width of [320, 390, 840, 1440]) {
  test(`journal and posting rules fit at ${width} px`, async ({ page }) => {
    await setPreferences(page, { lang: 'de', theme: 'light' })
    await serveCompany(page)
    await page.route('**/api/v1/fiscal-year*', (route) =>
      route.fulfill({
        json: { year: 2026, start: '2026-01-01', end: '2026-12-31', periods: [] },
      }),
    )
    await page.route('**/api/v1/postings?*', (route) => route.fulfill({ json: pageOf(POSTING) }))
    await page.route('**/api/v1/posting-rules?*', (route) => route.fulfill({ json: pageOf(RULE) }))
    await page.setViewportSize({ width, height: 800 })
    for (const [tab, table] of [
      ['journal', '.journal-table'],
      ['rules', '.rules-table'],
    ]) {
      await page.goto(`/accounting?tab=${tab}`)
      await expect(page.locator(`${table} tbody tr`)).toHaveCount(1)
      const metrics = await page.evaluate(() => ({
        scrollWidth: document.documentElement.scrollWidth,
        clientWidth: document.documentElement.clientWidth,
        // Details belong below their value; side by side they squeeze the words on narrow screens.
        misplaced: [...document.querySelectorAll('.data-table td .journal-detail')].filter(
          (detail) =>
            Math.abs(
              detail.getBoundingClientRect().left -
                detail.parentElement!.getBoundingClientRect().left,
            ) > 1,
        ).length,
      }))
      expect(metrics.scrollWidth, `horizontal scroll on ${tab}`).toBeLessThanOrEqual(
        metrics.clientWidth,
      )
      expect(metrics.misplaced, `details beside their value on ${tab}`).toBe(0)
    }
  })
}

for (const width of [320, 1440]) {
  test(`the account search and the removal of a line work at ${width} px`, async ({ page }) => {
    await setPreferences(page, { lang: 'de', theme: 'light' })
    await serveCompany(page)
    await page.route('**/api/v1/fiscal-year*', (route) =>
      route.fulfill({
        json: { year: 2026, start: '2026-01-01', end: '2026-12-31', periods: [] },
      }),
    )
    await page.route('**/api/v1/postings?*', (route) => route.fulfill({ json: pageOf(POSTING) }))
    await page.route('**/api/v1/accounts?*', (route) =>
      route.fulfill({
        json: {
          items: ['Kasse', 'Bank', 'Abziehbare Vorsteuer 19 %', 'Miete'].map((name, index) => ({
            number: ['1000', '1200', '1576', '4210'][index],
            name,
            type: 'asset',
            chart: 'skr03',
            active: true,
          })),
          page: 1,
          per_page: 100,
          total: 4,
        },
      }),
    )
    await page.setViewportSize({ width, height: 800 })
    await page.goto('/accounting?tab=journal')
    await page.getByRole('button', { name: 'Neue Buchung' }).click()
    await page.getByRole('button', { name: 'Zeile hinzufügen' }).click()
    await page.getByRole('button', { name: 'Buchen', exact: true }).click()
    await expect(page.getByRole('button', { name: /^Zeile 3: / })).not.toHaveCount(0)

    const accounts = page.getByRole('combobox', { name: /^Konto/ })
    const found = page.getByRole('listbox', { name: /^Konto/ }).getByRole('option')
    await accounts.first().click()
    await expect(found).toHaveCount(4)
    await accounts.first().fill('miet')
    await expect(found).toHaveCount(1)
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    )
    expect(overflow).toBeLessThanOrEqual(0)
    await found.first().click()
    await expect(accounts.first()).toHaveValue('4210 Miete')

    await page.getByRole('button', { name: /Zeile 2.*entfernen/i }).click()
    await expect(accounts).toHaveCount(2)
    await expect(page.getByRole('button', { name: /^Zeile 3: / })).toHaveCount(0)
  })
}
