// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { fakeClient, problem, renderPage } from '../../testing.tsx'
import { PartnerForm } from './PartnerForm.tsx'

const client = vi.hoisted(() => ({ current: null as unknown }))
const permissions = vi.hoisted(() => ({ current: ['masterdata.write'] as string[] }))
vi.mock('../../api/ApiProvider.tsx', () => ({ useApi: () => client.current }))
vi.mock('../../auth/Access.tsx', () => ({
  useAccess: () => ({ can: (...p: string[]) => p.some((x) => permissions.current.includes(x)) }),
}))

afterEach(() => {
  cleanup()
  client.current = null
  permissions.current = ['masterdata.write']
})

const meta = { version: 1, valid_from: '2026-01-01T00:00:00Z', valid_to: null, changed_by: 'ada' }

function renderForm(props: Partial<Parameters<typeof PartnerForm>[0]> = {}) {
  const onSaved = vi.fn()
  renderPage(
    <PartnerForm
      partner={null}
      defaultKind="customer"
      readOnly={false}
      onSaved={onSaved}
      onCancel={() => undefined}
      {...props}
    />,
  )
  return onSaved
}

describe('PartnerForm', () => {
  it('validates required fields before it calls the API', () => {
    const api = fakeClient({})
    client.current = api
    renderForm()
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    expect(api.POST).not.toHaveBeenCalled()
    expect(screen.getAllByText('Bitte ausfüllen').length).toBeGreaterThan(0)
  })

  it('creates a partner with the role of the tab and normalised optional fields', async () => {
    const api = fakeClient({ 'POST /api/v1/partners': { status: 201, body: { id: 'p1' } } })
    client.current = api
    const onSaved = renderForm({ defaultKind: 'supplier' })
    fireEvent.change(screen.getByLabelText(/^Name/), { target: { value: ' Zulieferer AG ' } })
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    await waitFor(() => expect(onSaved).toHaveBeenCalled())
    expect(api.POST.mock.calls[0]?.[1]?.body).toMatchObject({
      name: 'Zulieferer AG',
      supplier: true,
      customer: false,
      archived: false,
      number: null,
      payment_terms_days: null,
      contacts: [],
    })
  })

  it('shows server field errors next to the fields', async () => {
    const api = fakeClient({
      'POST /api/v1/partners': problem(422, { 'contacts[0].email': 'Ungültige E-Mail-Adresse' }),
    })
    client.current = api
    renderForm()
    fireEvent.change(screen.getByLabelText(/^Name/), { target: { value: 'Acme' } })
    fireEvent.click(screen.getByRole('button', { name: 'Ansprechpartner hinzufügen' }))
    fireEvent.change(screen.getByLabelText(/^Name.*/, { selector: '[name="contacts[0].name"]' }), {
      target: { value: 'Bob' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }))

    const email = (await waitFor(() => {
      const el = document.querySelector<HTMLInputElement>('[data-field="contacts[0].email"]')
      expect(el?.getAttribute('aria-invalid')).toBe('true')
      return el
    }))!
    const described = email.getAttribute('aria-describedby') ?? ''
    expect(document.getElementById(described.split(' ')[0]!)?.textContent).toContain(
      'Ungültige E-Mail-Adresse',
    )
    // summary names the field including the contact
    expect(screen.getByRole('button', { name: /Ansprechpartner 1: E-Mail/ })).toBeTruthy()
  })

  it('is read-only without write access', () => {
    client.current = fakeClient({})
    renderForm({
      readOnly: true,
      partner: { ...meta, id: 'p1', name: 'Acme', customer: true },
    })
    expect(screen.queryByRole('button', { name: 'Speichern' })).toBeNull()
    expect(screen.getByLabelText(/^Name/).matches(':disabled')).toBe(true)
    expect(screen.getByText('Du hast nur Lesezugriff auf diese Daten.')).toBeTruthy()
  })

  describe('VAT ID check', () => {
    const past = {
      id: 'c0',
      vat_id: 'DE123456789',
      partner_id: 'p1',
      outcome: 'unconfirmed',
      format_valid: true,
      checksum_valid: true,
      vies_status: 'unavailable',
      checked_at: '2026-02-01T10:00:00Z',
      checked_by: 'ada',
    }
    const stored = {
      ...meta,
      id: 'p1',
      name: 'Acme',
      customer: true,
      supplier: false,
      archived: false,
      vat_id: 'DE123456789',
      contacts: [],
    }

    it('checks the typed VAT ID of a stored partner, shows the details and the history', async () => {
      const api = fakeClient({
        'GET /api/v1/vat-checks': { body: [past] },
        'POST /api/v1/vat-checks': {
          status: 201,
          body: {
            ...past,
            id: 'c1',
            outcome: 'invalid',
            checksum_valid: false,
            vies_status: 'invalid',
          },
        },
      })
      client.current = api
      renderForm({ partner: stored as never })
      expect(await screen.findByText('ada')).toBeTruthy()
      expect(api.GET.mock.calls.at(-1)?.[1]?.params).toMatchObject({
        query: { partner_id: 'p1' },
      })

      fireEvent.click(screen.getByRole('button', { name: 'Prüfen' }))
      await waitFor(() => expect(api.POST).toHaveBeenCalled())
      expect(api.POST.mock.calls[0]?.[1]?.body).toEqual({
        vat_id: 'DE123456789',
        partner_id: 'p1',
      })
      expect(await screen.findByText('Prüfziffer')).toBeTruthy()
      expect(screen.getAllByText('Ungültig').length).toBeGreaterThan(0)
    })

    it('checks a typed VAT ID of a new partner without a partner link', async () => {
      const api = fakeClient({
        'POST /api/v1/vat-checks': {
          status: 201,
          body: { ...past, partner_id: null, outcome: 'valid' },
        },
      })
      client.current = api
      renderForm()
      const button = screen.getByRole('button', { name: 'Prüfen' })
      expect((button as HTMLButtonElement).disabled).toBe(true)
      fireEvent.change(screen.getByLabelText(/^USt-IdNr/), { target: { value: 'DE123456789' } })
      fireEvent.click(button)
      await waitFor(() => expect(api.POST).toHaveBeenCalled())
      expect(api.POST.mock.calls[0]?.[1]?.body).toEqual({
        vat_id: 'DE123456789',
        partner_id: null,
      })
      expect(api.GET).not.toHaveBeenCalled()
    })

    it('offers no check without masterdata.write but still lists past checks', async () => {
      permissions.current = ['masterdata.read']
      client.current = fakeClient({ 'GET /api/v1/vat-checks': { body: [past] } })
      renderForm({ partner: stored as never, readOnly: true })
      expect(await screen.findByText('ada')).toBeTruthy()
      expect(screen.queryByRole('button', { name: 'Prüfen' })).toBeNull()
    })
  })
})
