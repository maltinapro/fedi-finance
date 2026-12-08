// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react'
import { Route, Routes } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fakeClient, problem, renderPage } from '../testing.tsx'
import { Setup } from './Setup.tsx'
import { SETUP_DEFERRED_KEY } from './setup/setupState.ts'

const state = vi.hoisted(() => ({ client: null as unknown, permissions: [] as string[] }))
vi.mock('../api/ApiProvider.tsx', () => ({ useApi: () => state.client }))
vi.mock('../auth/Access.tsx', () => ({
  useAccess: () => ({ can: (...p: string[]) => p.some((x) => state.permissions.includes(x)) }),
}))

const meta = {
  version: 3,
  valid_from: '2026-03-01T10:00:00Z',
  valid_to: null,
  changed_by: 'ada',
}

const features = {
  bookkeeping: 'double_entry',
  charges_vat: true,
  register_details: true,
  small_business_note: false,
}

/** A company whose tax profile is still missing (first incomplete step: tax). */
const partial = {
  ...meta,
  name: 'Acme GmbH',
  legal_form: 'gmbh',
  address: { country: 'DE', city: 'Berlin' },
  currency: 'EUR',
  fiscal_year_start_month: 4,
  managing_directors: ['Ada Lovelace'],
  bank_accounts: [{ iban: 'DE02120300000000202051' }],
  appearance: { accent_color: '#0b57d0', footer_text: 'Fußzeile' },
  tax: { tax_mode: 'regular', onboarding_completed: false },
  visibility: {
    address: 'partner',
    email: 'partner',
    phone: 'private',
    website: 'public',
    vat_id: 'partner',
    tax_number: 'private',
    register: 'partner',
    managing_directors: 'public',
    bank_accounts: 'private',
  },
  features,
}

const complete = {
  ...partial,
  tax: {
    tax_mode: 'regular',
    chart_of_accounts: 'skr04',
    vat_period: 'quarterly',
    onboarding_completed: false,
  },
}

/** The server answers with the saved snapshot as the next version. */
const echo =
  (version = 4) =>
  ({ body }: { body?: unknown }) => ({
    body: { ...meta, version, ...(body as object), features },
  })

beforeEach(() => {
  state.permissions = ['settings.manage', 'masterdata.read', 'masterdata.write']
  sessionStorage.clear()
})
afterEach(cleanup)

const client = () => state.client as ReturnType<typeof fakeClient>
const putBody = (call = 0) => client().PUT.mock.calls[call]?.[1]?.body as Record<string, unknown>

function renderSetup() {
  return renderPage(
    <Routes>
      <Route path="/setup" element={<Setup />} />
      <Route path="/more/company" element={<p>Firmenseite</p>} />
      <Route path="/" element={<p>Startseite</p>} />
    </Routes>,
    { route: '/setup' },
  )
}

const field = (name: string) => document.querySelector(`[data-field="${name}"]`) as HTMLElement

describe('Setup wizard', () => {
  it('starts with the company step and opens the next step after saving', async () => {
    state.client = fakeClient({
      'GET /api/v1/company': problem(404),
      'PUT /api/v1/company': echo(1),
    })
    renderSetup()
    expect(await screen.findByText(/Schritt 1 von 5/)).toBeTruthy()
    // Later steps cannot be opened before the company exists.
    expect(
      (screen.getByRole('button', { name: /Zusammenfassung/ }) as HTMLButtonElement).disabled,
    ).toBe(true)
    // GmbH needs register details and management.
    expect(
      screen.getByRole('heading', { name: 'Handelsregister und Geschäftsführung' }),
    ).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: 'Weiter' }))
    expect(await screen.findByText(/Bitte 1 Angaben prüfen/)).toBeTruthy()
    expect(client().PUT).not.toHaveBeenCalled()

    fireEvent.change(screen.getByLabelText(/^Name/), { target: { value: 'Neu GmbH' } })
    fireEvent.click(screen.getByRole('button', { name: 'Weiter' }))
    expect(await screen.findByText(/Schritt 2 von 5/)).toBeTruthy()
    expect(putBody()).toMatchObject({
      name: 'Neu GmbH',
      legal_form: 'gmbh',
      currency: 'EUR',
      tax: { onboarding_completed: false },
    })
    expect(screen.getByLabelText(/^Kontenrahmen/)).toBeTruthy()
  })

  it('hides register details for legal forms without a register', async () => {
    state.client = fakeClient({ 'GET /api/v1/company': problem(404) })
    renderSetup()
    await screen.findByText(/Schritt 1 von 5/)
    fireEvent.change(field('legal_form'), { target: { value: 'freelancer' } })
    expect(
      screen.queryByRole('heading', { name: 'Handelsregister und Geschäftsführung' }),
    ).toBeNull()
    expect(field('register_court')).toBeNull()
  })

  it('reopens at the first incomplete step and keeps unrelated fields when saving it', async () => {
    state.client = fakeClient({
      'GET /api/v1/company': { body: partial },
      'PUT /api/v1/company': echo(),
    })
    renderSetup()
    expect(await screen.findByText(/Schritt 2 von 5/)).toBeTruthy()
    expect(
      screen.getByRole('button', { name: /Firma & Rechtsform/ }).getAttribute('aria-current'),
    ).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'Weiter' }))
    expect(await screen.findByText('Kontenrahmen: Bitte ausfüllen')).toBeTruthy()
    expect(screen.getByText('Umsatzsteuer-Voranmeldung: Bitte ausfüllen')).toBeTruthy()

    fireEvent.change(field('tax.chart_of_accounts'), { target: { value: 'skr03' } })
    fireEvent.change(field('tax.vat_period'), { target: { value: 'monthly' } })
    fireEvent.click(screen.getByRole('button', { name: 'Weiter' }))
    expect(await screen.findByText(/Schritt 3 von 5/)).toBeTruthy()
    expect(putBody()).toMatchObject({
      name: 'Acme GmbH',
      managing_directors: ['Ada Lovelace'],
      bank_accounts: [{ iban: 'DE02120300000000202051' }],
      fiscal_year_start_month: 4,
      appearance: { accent_color: '#0b57d0', footer_text: 'Fußzeile' },
      visibility: partial.visibility,
      tax: {
        tax_mode: 'regular',
        chart_of_accounts: 'skr03',
        vat_period: 'monthly',
        onboarding_completed: false,
      },
    })
  })

  it('shows 422 field errors of the step', async () => {
    state.client = fakeClient({
      'GET /api/v1/company': { body: partial },
      'PUT /api/v1/company': problem(422, { 'tax.chart_of_accounts': 'Unbekannter Kontenrahmen' }),
    })
    renderSetup()
    await screen.findByText(/Schritt 2 von 5/)
    fireEvent.change(field('tax.tax_mode'), { target: { value: 'small_business' } })
    expect(field('tax.vat_period')).toBeNull()
    fireEvent.change(field('tax.chart_of_accounts'), { target: { value: 'skr04' } })
    fireEvent.click(screen.getByRole('button', { name: 'Weiter' }))
    await waitFor(() =>
      expect(field('tax.chart_of_accounts').getAttribute('aria-invalid')).toBe('true'),
    )
    expect(screen.getByText('Kontenrahmen: Unbekannter Kontenrahmen')).toBeTruthy()
    expect(screen.getByText(/Schritt 2 von 5/)).toBeTruthy()
    expect(putBody()).toMatchObject({ tax: { tax_mode: 'small_business', vat_period: null } })
  })

  it('saves the tax step without advancing to refresh the feature preview', async () => {
    const small = {
      ...features,
      bookkeeping: 'cash_basis',
      charges_vat: false,
      small_business_note: true,
    }
    state.client = fakeClient({
      'GET /api/v1/company': { body: partial },
      'PUT /api/v1/company': ({ body }) => ({
        body: { ...meta, version: 4, ...(body as object), features: small },
      }),
    })
    renderSetup()
    await screen.findByText(/Schritt 2 von 5/)
    expect(screen.getByText('Doppelte Buchführung')).toBeTruthy()
    fireEvent.change(field('tax.tax_mode'), { target: { value: 'small_business' } })
    fireEvent.change(field('tax.chart_of_accounts'), { target: { value: 'skr03' } })
    fireEvent.click(screen.getByRole('button', { name: 'Speichern und Vorschau aktualisieren' }))
    await waitFor(() => expect(client().PUT).toHaveBeenCalledTimes(1))
    // Still on the tax step, now with the features derived by the server.
    expect(await screen.findByText('Einnahmenüberschussrechnung (EÜR)')).toBeTruthy()
    expect(screen.getByText(/Schritt 2 von 5/)).toBeTruthy()
    expect((field('tax.tax_mode') as HTMLSelectElement).value).toBe('small_business')
  })

  it('skips the optional bank step without saving and allows going back', async () => {
    state.client = fakeClient({ 'GET /api/v1/company': { body: complete } })
    renderSetup()
    expect(await screen.findByText(/Schritt 5 von 5/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Bankverbindung bearbeiten' }))
    expect(await screen.findByText(/Schritt 3 von 5/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Überspringen' }))
    expect(await screen.findByText(/Schritt 4 von 5/)).toBeTruthy()
    expect(screen.getByRole('heading', { name: 'PDFCraft-Backup importieren' })).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Zurück' }))
    expect(await screen.findByText(/Schritt 3 von 5/)).toBeTruthy()
    expect(client().PUT).not.toHaveBeenCalled()
  })

  it('does not save an unchanged step again', async () => {
    state.client = fakeClient({ 'GET /api/v1/company': { body: complete } })
    renderSetup()
    await screen.findByText(/Schritt 5 von 5/)
    fireEvent.click(screen.getByRole('button', { name: 'Steuerprofil bearbeiten' }))
    expect(await screen.findByText(/Schritt 2 von 5/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Weiter' }))
    expect(await screen.findByText(/Schritt 3 von 5/)).toBeTruthy()
    expect(client().PUT).not.toHaveBeenCalled()
  })

  it('adds a bank account and requires its IBAN', async () => {
    state.client = fakeClient({
      'GET /api/v1/company': { body: { ...complete, bank_accounts: [] } },
      'PUT /api/v1/company': echo(),
    })
    renderSetup()
    await screen.findByText(/Schritt 5 von 5/)
    fireEvent.click(screen.getByRole('button', { name: 'Bankverbindung bearbeiten' }))
    expect(await screen.findByText('Noch keine Bankverbindung erfasst.')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Bankverbindung hinzufügen' }))
    fireEvent.click(screen.getByRole('button', { name: 'Weiter' }))
    expect(await screen.findByText('Bankverbindung 1: IBAN: Bitte ausfüllen')).toBeTruthy()
    fireEvent.change(field('bank_accounts[0].iban'), {
      target: { value: 'DE02120300000000202051' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Weiter' }))
    expect(await screen.findByText(/Schritt 4 von 5/)).toBeTruthy()
    expect(putBody()).toMatchObject({
      bank_accounts: [{ iban: 'DE02120300000000202051', bic: null }],
      tax: complete.tax,
      visibility: complete.visibility,
    })
  })

  it('completes the setup with onboarding_completed and opens the company page', async () => {
    state.client = fakeClient({
      'GET /api/v1/company': { body: complete },
      'PUT /api/v1/company': echo(),
    })
    renderSetup()
    expect(await screen.findByText(/Schritt 5 von 5/)).toBeTruthy()
    expect(screen.getByText('Acme GmbH')).toBeTruthy()
    expect(screen.getByText('DE02120300000000202051')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Einrichtung abschließen' }))
    expect(await screen.findByText('Firmenseite')).toBeTruthy()
    expect(putBody()).toMatchObject({
      name: 'Acme GmbH',
      appearance: { accent_color: '#0b57d0' },
      visibility: complete.visibility,
      bank_accounts: [{ iban: 'DE02120300000000202051' }],
      tax: {
        tax_mode: 'regular',
        chart_of_accounts: 'skr04',
        vat_period: 'quarterly',
        onboarding_completed: true,
      },
    })
  })

  it('offers the logo upload on the summary and stays there', async () => {
    const logo = { sha256: 'abc123', media_type: 'image/png', size: 1024 }
    state.client = fakeClient({
      'GET /api/v1/company': { body: complete },
      'PUT /api/v1/company/logo': {
        body: { ...complete, version: 4, appearance: { ...complete.appearance, logo } },
      },
      'GET /api/v1/tenant/logo': { body: new Blob(['png'], { type: 'image/png' }) },
      'PUT /api/v1/company': echo(5),
    })
    vi.stubGlobal(
      'URL',
      Object.assign(URL, { createObjectURL: vi.fn(() => 'blob:logo'), revokeObjectURL: vi.fn() }),
    )
    renderSetup()
    await screen.findByText(/Schritt 5 von 5/)
    expect(screen.getByText('Kein Logo hinterlegt.')).toBeTruthy()
    expect(screen.queryByLabelText('Unterschrift hochladen')).toBeNull()
    const file = new File([new Uint8Array(8)], 'logo.png', { type: 'image/png' })
    fireEvent.change(screen.getByLabelText('Logo hochladen'), { target: { files: [file] } })
    expect(await screen.findByText('Logo gespeichert.')).toBeTruthy()
    expect(await screen.findByRole('img', { name: 'Vorschau des Logos' })).toBeTruthy()
    expect(screen.getByText(/Schritt 5 von 5/)).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: 'Einrichtung abschließen' }))
    expect(await screen.findByText('Firmenseite')).toBeTruthy()
    expect(client().PUT).toHaveBeenCalledWith('/api/v1/company', expect.anything())
    vi.unstubAllGlobals()
  })

  it('returns to the start page without master data access after completing', async () => {
    state.permissions = ['settings.manage']
    state.client = fakeClient({
      'GET /api/v1/company': { body: complete },
      'PUT /api/v1/company': echo(),
    })
    renderSetup()
    await screen.findByText(/Schritt 5 von 5/)
    fireEvent.click(screen.getByRole('button', { name: 'Einrichtung abschließen' }))
    expect(await screen.findByText('Startseite')).toBeTruthy()
  })

  it('defers the setup for the session via "Später einrichten"', async () => {
    state.client = fakeClient({ 'GET /api/v1/company': problem(404) })
    renderSetup()
    await screen.findByText(/Schritt 1 von 5/)
    fireEvent.click(screen.getByRole('link', { name: 'Später einrichten' }))
    expect(await screen.findByText('Startseite')).toBeTruthy()
    expect(sessionStorage.getItem(SETUP_DEFERRED_KEY)).toBe('1')
  })

  it('explains the missing permission instead of showing the form', async () => {
    state.permissions = ['masterdata.read']
    state.client = fakeClient({ 'GET /api/v1/company': { body: partial } })
    renderSetup()
    expect(screen.getByText(/Berechtigung, Einstellungen zu verwalten/)).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Weiter' })).toBeNull()
    expect(document.querySelector('form')).toBeNull()
    expect(client().GET).not.toHaveBeenCalled()
  })
})
