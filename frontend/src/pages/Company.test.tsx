// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fakeClient, problem, renderPage } from '../testing.tsx'
import { Company } from './Company.tsx'

const state = vi.hoisted(() => ({ client: null as unknown, permissions: [] as string[] }))
vi.mock('../api/ApiProvider.tsx', () => ({ useApi: () => state.client }))
vi.mock('../auth/Access.tsx', () => ({
  useAccess: () => ({ can: (...p: string[]) => p.some((x) => state.permissions.includes(x)) }),
  RequirePermission: ({
    permissions,
    children,
  }: {
    permissions: string[]
    children: React.ReactNode
  }) => (permissions.some((p) => state.permissions.includes(p)) ? children : <p>Kein Zugriff</p>),
}))

const company = {
  version: 2,
  valid_from: '2026-03-01T10:00:00Z',
  valid_to: null,
  changed_by: 'ada',
  name: 'Acme GmbH',
  legal_form: 'gmbh',
  address: { country: 'DE', city: 'Berlin' },
  currency: 'EUR',
  fiscal_year_start_month: 1,
  managing_directors: ['Ada Lovelace'],
  bank_accounts: [{ iban: 'DE02120300000000202051' }],
  appearance: { accent_color: '#0b57d0' },
  tax: {
    tax_mode: 'regular',
    chart_of_accounts: 'skr04',
    vat_period: 'quarterly',
    onboarding_completed: true,
  },
  visibility: {
    address: 'partner',
    email: 'partner',
    phone: 'private',
    website: 'public',
    vat_id: 'partner',
    tax_number: 'private',
    register: 'partner',
    bank_accounts: 'private',
  },
  features: {
    bookkeeping: 'double_entry',
    charges_vat: true,
    register_details: true,
    small_business_note: false,
  },
}

beforeEach(() => {
  state.permissions = ['masterdata.read', 'settings.manage']
})
afterEach(cleanup)

const client = () => state.client as ReturnType<typeof fakeClient>

describe('Company page', () => {
  it('shows an empty form with defaults while the company is not configured', async () => {
    state.client = fakeClient({
      'GET /api/v1/company': problem(404),
      'PUT /api/v1/company': { body: company },
    })
    renderPage(<Company />)
    expect(await screen.findByText(/noch nicht eingerichtet/)).toBeTruthy()
    expect((screen.getByLabelText(/^Währung/) as HTMLInputElement).value).toBe('EUR')
    expect(screen.queryByRole('heading', { name: 'Änderungsverlauf' })).toBeNull()

    fireEvent.change(screen.getByLabelText(/^Name/), { target: { value: 'Neu GmbH' } })
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    await waitFor(() => expect(client().PUT).toHaveBeenCalled())
    expect(client().PUT.mock.calls[0]?.[1]?.body).toMatchObject({
      name: 'Neu GmbH',
      legal_form: 'gmbh',
      currency: 'EUR',
      fiscal_year_start_month: 1,
      address: { country: 'DE' },
      managing_directors: [],
      bank_accounts: [],
    })
  })

  it('loads the company, saves changes and shows 422 errors at bank account fields', async () => {
    state.client = fakeClient({
      'GET /api/v1/company': { body: company },
      'GET /api/v1/company/history': { body: [company] },
      'PUT /api/v1/company': problem(422, { 'bank_accounts[0].iban': 'IBAN ungültig' }),
    })
    renderPage(<Company />)
    expect(await screen.findByDisplayValue('Acme GmbH')).toBeTruthy()
    expect(screen.getByDisplayValue('Ada Lovelace')).toBeTruthy()
    expect(await screen.findByRole('heading', { name: 'Änderungsverlauf' })).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    await waitFor(() =>
      expect(
        document
          .querySelector('[data-field="bank_accounts[0].iban"]')
          ?.getAttribute('aria-invalid'),
      ).toBe('true'),
    )
    expect(screen.getAllByText('IBAN ungültig').length).toBeGreaterThan(0)
    expect(client().PUT.mock.calls[0]?.[1]?.body).toMatchObject({
      appearance: { accent_color: '#0b57d0', font: null },
    })
  })

  it('is read-only without settings.manage', async () => {
    state.permissions = ['masterdata.read']
    state.client = fakeClient({
      'GET /api/v1/company': { body: company },
      'GET /api/v1/company/history': { body: [company] },
    })
    renderPage(<Company />)
    const name = await screen.findByDisplayValue('Acme GmbH')
    expect(name.matches(':disabled')).toBe(true)
    expect(screen.queryByRole('button', { name: 'Speichern' })).toBeNull()
    expect(screen.getByText(/Nur der Inhaber/)).toBeTruthy()
  })

  it('keeps tax profile and visibility on save and offers the choices', async () => {
    state.client = fakeClient({
      'GET /api/v1/company': { body: company },
      'GET /api/v1/company/history': { body: [company] },
      'PUT /api/v1/company': { body: company },
    })
    renderPage(<Company />)
    await screen.findByDisplayValue('Acme GmbH')
    expect(screen.queryByText('Einrichtung')).toBeNull()
    expect(screen.getByText('Doppelte Buchführung')).toBeTruthy()

    fireEvent.change(document.querySelector('[data-field="visibility.phone"]')!, {
      target: { value: 'public' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    await waitFor(() => expect(client().PUT).toHaveBeenCalled())
    expect(client().PUT.mock.calls[0]?.[1]?.body).toMatchObject({
      tax: {
        tax_mode: 'regular',
        chart_of_accounts: 'skr04',
        vat_period: 'quarterly',
        onboarding_completed: true,
      },
      visibility: { phone: 'public', address: 'partner', vat_id: 'partner' },
    })
  })

  it('hides the VAT period for small businesses and does not send it', async () => {
    state.client = fakeClient({
      'GET /api/v1/company': { body: company },
      'GET /api/v1/company/history': { body: [company] },
      'PUT /api/v1/company': { body: company },
    })
    renderPage(<Company />)
    await screen.findByDisplayValue('Acme GmbH')
    expect(document.querySelector('[data-field="tax.vat_period"]')).not.toBeNull()
    fireEvent.change(document.querySelector('[data-field="tax.tax_mode"]')!, {
      target: { value: 'small_business' },
    })
    expect(document.querySelector('[data-field="tax.vat_period"]')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    await waitFor(() => expect(client().PUT).toHaveBeenCalled())
    expect(client().PUT.mock.calls[0]?.[1]?.body).toMatchObject({
      tax: { tax_mode: 'small_business', vat_period: null },
    })
  })

  it('guides the setup while the onboarding is not completed', async () => {
    const open = { ...company, tax: { ...company.tax, onboarding_completed: false } }
    state.client = fakeClient({
      'GET /api/v1/company': { body: open },
      'GET /api/v1/company/history': { body: [open] },
    })
    renderPage(<Company />)
    expect(await screen.findByText('Einrichtung')).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Einrichtung starten' }).getAttribute('href')).toBe(
      '/setup',
    )
  })

  it('guides the setup when the company does not exist', async () => {
    state.client = fakeClient({ 'GET /api/v1/company': problem(404) })
    renderPage(<Company />)
    expect(await screen.findByText('Einrichtung')).toBeTruthy()
  })

  it('does not offer the wizard without settings.manage', async () => {
    state.permissions = ['masterdata.read']
    state.client = fakeClient({ 'GET /api/v1/company': problem(404) })
    renderPage(<Company />)
    expect(await screen.findByText('Einrichtung')).toBeTruthy()
    expect(screen.queryByRole('link', { name: 'Einrichtung starten' })).toBeNull()
  })

  describe('PDFCraft backup import', () => {
    const report = (dryRun: boolean, overrides = {}) => ({
      dry_run: dryRun,
      backup_version: 1,
      company: { outcome: 'created', errors: [] },
      partners: {
        created: 1,
        duplicates: 1,
        errors: 0,
        dry_run: dryRun,
        ignored_columns: [],
        rows: [
          { line: 1, name: 'Neu', status: 'created', errors: [] },
          {
            line: 2,
            name: 'Doppelt',
            status: 'duplicate',
            duplicate_reason: 'vat_id',
            errors: [],
          },
        ],
      },
      articles: {
        created: 0,
        duplicates: 0,
        errors: 0,
        dry_run: dryRun,
        ignored_columns: [],
        rows: [],
      },
      not_imported: { archive_entries: 0, documents: 3, images: false },
      ...overrides,
    })
    beforeEach(() => {
      state.permissions = ['masterdata.read', 'masterdata.write', 'settings.manage']
    })
    const backup = new File([JSON.stringify({ version: 1 })], 'backup.json', {
      type: 'application/json',
    })

    it('previews with dry_run, shows the report and then imports for real', async () => {
      state.client = fakeClient({
        'GET /api/v1/company': problem(404),
        'POST /api/v1/import/pdfcraft': (o) => ({
          body: report((o.body as { dry_run: boolean }).dry_run),
        }),
      })
      renderPage(<Company />)
      const input = await screen.findByLabelText(/Backup-Datei/)
      fireEvent.click(screen.getByRole('checkbox', { name: /ersetzen/ }))
      fireEvent.change(input, { target: { files: [backup] } })
      const preview = screen.getByRole('button', { name: /Vorschau/ })
      await waitFor(() => expect((preview as HTMLButtonElement).disabled).toBe(false))
      fireEvent.click(preview)

      expect(await screen.findByText('Doppelt')).toBeTruthy()
      expect(screen.queryByText('Neu')).toBeNull()
      expect(screen.getByText(/3 gespeicherte Belege/)).toBeTruthy()
      expect(client().POST.mock.calls[0]?.[1]?.body).toEqual({
        backup: { version: 1 },
        dry_run: true,
        overwrite_company: true,
      })

      fireEvent.click(screen.getByRole('button', { name: /Import durchführen/ }))
      await waitFor(() => expect(client().POST).toHaveBeenCalledTimes(2))
      expect(client().POST.mock.calls[1]?.[1]?.body).toMatchObject({ dry_run: false })
    })

    it('rejects files that are not a JSON object', async () => {
      state.client = fakeClient({ 'GET /api/v1/company': problem(404) })
      renderPage(<Company />)
      const input = await screen.findByLabelText(/Backup-Datei/)
      fireEvent.change(input, { target: { files: [new File(['[1]'], 'x.json')] } })
      expect(await screen.findByText(/kein gültiges JSON-Objekt/)).toBeTruthy()
      expect(client().POST).not.toHaveBeenCalled()
    })

    it('is hidden without masterdata.write', async () => {
      state.permissions = ['masterdata.read']
      state.client = fakeClient({ 'GET /api/v1/company': problem(404) })
      renderPage(<Company />)
      await screen.findByText(/noch nicht eingerichtet/)
      expect(screen.queryByLabelText(/Backup-Datei/)).toBeNull()
    })
  })
})
