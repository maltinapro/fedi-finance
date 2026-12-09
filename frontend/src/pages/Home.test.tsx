// @vitest-environment jsdom
import { cleanup, screen } from '@testing-library/react'
import { Route, Routes } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fakeClient, problem, renderPage } from '../testing.tsx'
import { Home } from './Home.tsx'
import { resetSetupRedirect, SETUP_DEFERRED_KEY, setupRedirectDone } from './setup/setupState.ts'

const state = vi.hoisted(() => ({ client: null as unknown, permissions: [] as string[] }))
vi.mock('../api/ApiProvider.tsx', () => ({ useApi: () => state.client }))
vi.mock('../auth/Access.tsx', () => ({
  useAccess: () => ({
    me: { subject: 'u1', name: 'Ada' },
    can: (...p: string[]) => p.some((x) => state.permissions.includes(x)),
  }),
}))

const company = (onboardingCompleted: boolean) => ({
  version: 1,
  valid_from: '2026-03-01T10:00:00Z',
  valid_to: null,
  changed_by: 'ada',
  name: 'Acme GmbH',
  legal_form: 'gmbh',
  address: { country: 'DE' },
  currency: 'EUR',
  fiscal_year_start_month: 1,
  tax: { tax_mode: 'regular', onboarding_completed: onboardingCompleted },
  features: {
    bookkeeping: 'double_entry',
    charges_vat: true,
    register_details: true,
    small_business_note: false,
  },
})

beforeEach(() => {
  state.permissions = ['settings.manage', 'masterdata.read']
  sessionStorage.clear()
  resetSetupRedirect()
})
afterEach(cleanup)

const client = () => state.client as ReturnType<typeof fakeClient>

function renderHome() {
  return renderPage(
    <Routes>
      <Route path="/" element={<Home />} />
      <Route path="/setup" element={<p>Assistent</p>} />
    </Routes>,
  )
}

describe('Home and the setup redirect', () => {
  it('sends an owner without company to the wizard once', async () => {
    state.client = fakeClient({ 'GET /api/v1/company': problem(404) })
    renderHome()
    expect(await screen.findByText('Assistent')).toBeTruthy()
    expect(setupRedirectDone()).toBe(true)

    // A second visit of the start page in the same app load shows the setup card instead.
    cleanup()
    renderHome()
    expect(await screen.findByRole('heading', { name: 'Unternehmen einrichten' })).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Einrichtung starten' }).getAttribute('href')).toBe(
      '/setup',
    )
  })

  it('redirects while the onboarding is not completed', async () => {
    state.client = fakeClient({ 'GET /api/v1/company': { body: company(false) } })
    renderHome()
    expect(await screen.findByText('Assistent')).toBeTruthy()
  })

  it('does not redirect once the onboarding is completed', async () => {
    state.client = fakeClient({ 'GET /api/v1/company': { body: company(true) } })
    renderHome()
    expect(await screen.findByRole('heading', { name: 'Willkommen, Ada' })).toBeTruthy()
    expect(screen.queryByText('Unternehmen einrichten')).toBeNull()
    expect(setupRedirectDone()).toBe(false)
  })

  it('does not redirect after "Später einrichten" in this session', async () => {
    sessionStorage.setItem(SETUP_DEFERRED_KEY, '1')
    state.client = fakeClient({ 'GET /api/v1/company': problem(404) })
    renderHome()
    expect(await screen.findByRole('heading', { name: 'Unternehmen einrichten' })).toBeTruthy()
    expect(screen.getByRole('heading', { name: 'Willkommen, Ada' })).toBeTruthy()
    expect(screen.queryByText('Assistent')).toBeNull()
  })

  it('neither redirects nor loads the company without settings.manage', async () => {
    state.permissions = ['masterdata.read']
    state.client = fakeClient({ 'GET /api/v1/company': problem(404) })
    renderHome()
    expect(await screen.findByRole('heading', { name: 'Willkommen, Ada' })).toBeTruthy()
    expect(screen.queryByText('Unternehmen einrichten')).toBeNull()
    expect(client().GET).not.toHaveBeenCalled()
  })
})
