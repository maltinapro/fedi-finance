// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { fakeClient, problem, renderPage } from '../../testing.tsx'
import { FederatedPartnerForm } from './FederatedPartnerForm.tsx'

const client = vi.hoisted(() => ({ current: null as unknown }))
const permissions = vi.hoisted(() => ({
  current: ['masterdata.write', 'federation.manage'] as string[],
}))
vi.mock('../../api/ApiProvider.tsx', () => ({ useApi: () => client.current }))
vi.mock('../../auth/Access.tsx', () => ({
  useAccess: () => ({ can: (...p: string[]) => p.some((x) => permissions.current.includes(x)) }),
}))

afterEach(() => {
  cleanup()
  client.current = null
  permissions.current = ['masterdata.write', 'federation.manage']
})

const meta = { version: 1, valid_from: '2026-01-01T00:00:00Z', valid_to: null, changed_by: 'ada' }
const link = {
  actor_url: 'https://f1.com/actor',
  domain: 'f1.com',
  state: 'requested',
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
}

function renderForm() {
  const onSaved = vi.fn()
  renderPage(<FederatedPartnerForm onSaved={onSaved} onCancel={() => undefined} />)
  return onSaved
}

describe('FederatedPartnerForm', () => {
  it('asks for the domain and a role before it calls the API', () => {
    const api = fakeClient({})
    client.current = api
    renderForm()
    fireEvent.click(screen.getByLabelText('Kunde'))
    fireEvent.click(screen.getByRole('button', { name: 'Partner hinzufügen' }))
    expect(api.POST).not.toHaveBeenCalled()
    expect(screen.getAllByText('Bitte ausfüllen').length).toBeGreaterThan(0)
    expect(screen.getByText('Kunde, Lieferant oder beides wählen')).toBeTruthy()
  })

  it('adds the partner by its normalised domain and shows the state of the link', async () => {
    const api = fakeClient({
      'POST /api/v1/partners/federated': {
        status: 201,
        body: {
          partner: { ...meta, id: 'p1', name: 'F1 GmbH', source: 'federated' },
          link,
        },
      },
    })
    client.current = api
    const onSaved = renderForm()
    fireEvent.change(screen.getByLabelText(/^Domain des Partners/), {
      target: { value: ' F1.com ' },
    })
    fireEvent.click(screen.getByLabelText('Lieferant'))
    fireEvent.click(screen.getByRole('button', { name: 'Partner hinzufügen' }))

    expect(await screen.findByText('F1 GmbH wurde hinzugefügt')).toBeTruthy()
    expect(api.POST.mock.calls[0]?.[1]?.body).toEqual({
      domain: 'f1.com',
      customer: true,
      supplier: true,
    })
    expect(screen.getByText(/Die Anfrage an f1.com ist gesendet/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Zurück zur Liste' }))
    expect(onSaved).toHaveBeenCalled()
  })

  it('shows what the server says next to the domain', async () => {
    client.current = fakeClient({
      'POST /api/v1/partners/federated': problem(422, { domain: 'Das ist die eigene Domain' }),
    })
    renderForm()
    fireEvent.change(screen.getByLabelText(/^Domain des Partners/), {
      target: { value: 'f2.com' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Partner hinzufügen' }))
    await waitFor(() =>
      expect(document.querySelector('[data-field="domain"]')?.getAttribute('aria-invalid')).toBe(
        'true',
      ),
    )
    expect(screen.getAllByText('Das ist die eigene Domain').length).toBeGreaterThan(0)
  })

  it('does not offer the form without the permission to manage the federation', () => {
    permissions.current = ['masterdata.write']
    client.current = fakeClient({})
    renderForm()
    expect(screen.queryByRole('button', { name: 'Partner hinzufügen' })).toBeNull()
    expect(screen.getByText(/Föderation zu verwalten/)).toBeTruthy()
  })
})
