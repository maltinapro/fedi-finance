// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fakeClient, problem, renderPage } from '../../testing.tsx'
import { Accounting } from './Accounting.tsx'

const state = vi.hoisted(() => ({ client: null as unknown, permissions: [] as string[] }))
vi.mock('../../api/ApiProvider.tsx', () => ({ useApi: () => state.client }))
vi.mock('../../auth/Access.tsx', () => ({
  useAccess: () => ({ can: (...p: string[]) => p.some((x) => state.permissions.includes(x)) }),
  RequirePermission: ({
    permissions,
    children,
  }: {
    permissions: string[]
    children: React.ReactNode
  }) => (permissions.some((p) => state.permissions.includes(p)) ? children : <p>Kein Zugriff</p>),
}))

const meta = { created_by: 'user:1', created_at: '2026-12-01T10:00:00Z', updated_by: 'user:1' }
const bank = {
  ...meta,
  number: '1200',
  name: 'Bank',
  type: 'asset',
  chart: 'skr03',
  active: true,
  updated_at: '2026-12-01T10:00:00Z',
}
const own = { ...bank, number: '90000', name: 'Verrechnung', chart: null, type: 'statistical' }

let calls: { method: string; body?: unknown; params?: Record<string, unknown> }[] = []

function api(items: unknown[] = [bank, own]) {
  const client = fakeClient({
    'GET /api/v1/accounts': (o) => {
      calls.push({ method: 'GET', params: o.params })
      return { body: { items, total: items.length, page: 1, per_page: 50 } }
    },
    'POST /api/v1/accounts': (o) => {
      calls.push({ method: 'POST', body: o.body })
      return { status: 201, body: { ...bank, ...(o.body as object) } }
    },
    'PUT /api/v1/accounts/{number}': (o) => {
      calls.push({ method: 'PUT', body: o.body, params: o.params })
      return { body: bank }
    },
    'DELETE /api/v1/accounts': () => {
      calls.push({ method: 'RESET' })
      return { body: { deleted: 2 } }
    },
    'POST /api/v1/accounts/import': (o) => {
      calls.push({ method: 'IMPORT', body: o.body })
      return { body: { chart: 'skr04', added: 12, skipped: 3 } }
    },
  })
  return client
}

beforeEach(() => {
  calls = []
  state.permissions = ['bookings.read', 'bookings.write']
  state.client = api()
})
afterEach(cleanup)

describe('Accounting', () => {
  it('lists the accounts with kind and origin', async () => {
    renderPage(<Accounting />)
    expect(await screen.findByText('Bank')).toBeTruthy()
    expect(screen.getByText('Aktiv (Vermögen)', { selector: 'td' })).toBeTruthy()
    expect(screen.getByText('SKR 03')).toBeTruthy()
    expect(screen.getByText('Eigenes Konto', { selector: 'td' })).toBeTruthy()
    expect(screen.getByText('Statistisch', { selector: 'td' })).toBeTruthy()
  })

  it('is read-only without bookings.write', async () => {
    state.permissions = ['bookings.read']
    renderPage(<Accounting />)
    await screen.findByText('Bank')
    expect(screen.queryByText('Konto anlegen')).toBeNull()
    expect(screen.queryByText('Kontenrahmen importieren')).toBeNull()
    expect(screen.queryByText('Deaktivieren')).toBeNull()
    expect(screen.getByRole('button', { name: 'Ansehen: 1200 Bank' })).toBeTruthy()
  })

  it('shows only the empty state with reports.read alone', () => {
    state.permissions = ['reports.read']
    renderPage(<Accounting />)
    expect(screen.getByText('Noch keine Buchungen')).toBeTruthy()
    expect(calls).toHaveLength(0)
  })

  it('shows an empty state that points to the import', async () => {
    state.client = api([])
    renderPage(<Accounting />)
    expect(await screen.findByText('Noch keine Konten')).toBeTruthy()
  })

  it('filters by kind', async () => {
    renderPage(<Accounting />)
    await screen.findByText('Bank')
    fireEvent.change(screen.getByLabelText('Kontoart'), { target: { value: 'revenue' } })
    await waitFor(() =>
      expect(
        calls.some((c) => (c.params?.query as { type?: string } | undefined)?.type === 'revenue'),
      ).toBe(true),
    )
  })

  it('creates an account after validating the number', async () => {
    renderPage(<Accounting />)
    await screen.findByText('Bank')
    fireEvent.click(screen.getByText('Konto anlegen'))
    fireEvent.change(await screen.findByLabelText(/^Kontonummer/), { target: { value: '12' } })
    fireEvent.change(screen.getByLabelText(/^Bezeichnung|^Name/), {
      target: { value: 'Sparkasse' },
    })
    fireEvent.change(screen.getByLabelText(/^Kontoart/), { target: { value: 'asset' } })
    fireEvent.click(screen.getByText('Speichern'))
    expect((await screen.findAllByText('4 bis 8 Ziffern erforderlich')).length).toBeGreaterThan(0)
    expect(calls.some((c) => c.method === 'POST')).toBe(false)

    fireEvent.change(screen.getByLabelText(/^Kontonummer/), { target: { value: '12000' } })
    fireEvent.click(screen.getByText('Speichern'))
    await waitFor(() =>
      expect(calls.find((c) => c.method === 'POST')?.body).toEqual({
        number: '12000',
        name: 'Sparkasse',
        type: 'asset',
      }),
    )
  })

  it('shows a server conflict at the number field', async () => {
    state.client = fakeClient({
      'GET /api/v1/accounts': { body: { items: [], total: 0, page: 1, per_page: 50 } },
      'POST /api/v1/accounts': problem(422, { number: 'Konto existiert bereits' }),
    })
    renderPage(<Accounting />)
    fireEvent.click(await screen.findByText('Konto anlegen', { selector: 'button' }))
    fireEvent.change(await screen.findByLabelText(/^Kontonummer/), { target: { value: '1200' } })
    fireEvent.change(screen.getByLabelText(/^Name/), { target: { value: 'Bank' } })
    fireEvent.change(screen.getByLabelText(/^Kontoart/), { target: { value: 'asset' } })
    fireEvent.click(screen.getByText('Speichern'))
    expect((await screen.findAllByText('Konto existiert bereits')).length).toBeGreaterThan(0)
  })

  it('edits without the number and deactivates an account', async () => {
    renderPage(<Accounting />)
    await screen.findByText('Bank')
    fireEvent.click(screen.getByRole('button', { name: 'Deaktivieren: 1200 Bank' }))
    await waitFor(() => {
      const put = calls.find((c) => c.method === 'PUT')
      expect(put?.body).toEqual({ name: 'Bank', type: 'asset', active: false })
      expect(put?.params).toEqual({ path: { number: '1200' } })
    })

    fireEvent.click(screen.getByRole('button', { name: 'Bearbeiten: 1200 Bank' }))
    const number = (await screen.findByLabelText(/^Kontonummer/)) as HTMLInputElement
    expect(number.disabled).toBe(true)
  })

  it('explains that the kind of an account with postings is locked', async () => {
    state.client = fakeClient({
      'GET /api/v1/accounts': () => ({
        body: { items: [bank], total: 1, page: 1, per_page: 50 },
      }),
      'PUT /api/v1/accounts/{number}': problem(409),
    })
    renderPage(<Accounting />)
    fireEvent.click(await screen.findByRole('button', { name: 'Bearbeiten: 1200 Bank' }))
    fireEvent.change(await screen.findByLabelText(/^Kontoart/), { target: { value: 'expense' } })
    fireEvent.click(screen.getByText('Speichern'))
    expect(await screen.findByText(/Seine Kontoart lässt sich nicht mehr ändern/)).toBeTruthy()
    expect(screen.queryByText(/existiert bereits/)).toBeNull()
  })

  it('resets the chart after showing how many accounts are deleted', async () => {
    renderPage(<Accounting />)
    await screen.findByText('Bank')
    fireEvent.click(screen.getByText('Kontenplan zurücksetzen'))
    expect(await screen.findByText(/Löscht alle 2 Konten/)).toBeTruthy()
    fireEvent.click(screen.getByText('Alle Konten löschen'))
    expect(await screen.findByText(/Kontenplan zurückgesetzt: 2 Konten gelöscht/)).toBeTruthy()
    expect(calls.some((c) => c.method === 'RESET')).toBe(true)
  })

  it('explains in German why the reset is refused once accounts are in use', async () => {
    state.client = fakeClient({
      'GET /api/v1/accounts': () => ({
        body: { items: [bank], total: 1, page: 1, per_page: 50 },
      }),
      'DELETE /api/v1/accounts': problem(409),
    })
    renderPage(<Accounting />)
    await screen.findByText('Bank')
    fireEvent.click(screen.getByText('Kontenplan zurücksetzen'))
    await screen.findByText(/Löscht alle 1 Konten/)
    fireEvent.click(screen.getByText('Alle Konten löschen'))
    expect(await screen.findByText(/weil Konten bereits bebucht sind/)).toBeTruthy()
  })

  it('does not offer the reset without the permission to post', async () => {
    state.permissions = ['bookings.read']
    renderPage(<Accounting />)
    await screen.findByText('Bank')
    expect(screen.queryByText('Kontenplan zurücksetzen')).toBeNull()
  })

  it('imports the standard chart and reports the result', async () => {
    renderPage(<Accounting />)
    await screen.findByText('Bank')
    fireEvent.click(screen.getByText('Kontenrahmen importieren'))
    fireEvent.change(await screen.findByLabelText('Kontenrahmen'), { target: { value: 'skr04' } })
    fireEvent.click(screen.getByText('Importieren'))
    expect(await screen.findByText('SKR 04 importiert: 12 neu, 3 bereits vorhanden.')).toBeTruthy()
    expect(calls.find((c) => c.method === 'IMPORT')?.body).toEqual({ chart: 'skr04' })
  })

  it('shows the conflict message of a second chart', async () => {
    state.client = fakeClient({
      'GET /api/v1/accounts': { body: { items: [bank], total: 1, page: 1, per_page: 50 } },
      'POST /api/v1/accounts/import': problem(409),
    })
    renderPage(<Accounting />)
    await screen.findByText('Bank')
    fireEvent.click(screen.getByText('Kontenrahmen importieren'))
    fireEvent.click(await screen.findByText('Importieren'))
    expect(
      await screen.findByText(
        'Es gibt bereits Konten eines anderen Standardkontenrahmens. Standardkontenrahmen werden nicht gemischt.',
      ),
    ).toBeTruthy()
  })

  it('translates the conflict message of the server and names the existing chart', async () => {
    state.client = fakeClient({
      'GET /api/v1/accounts': { body: { items: [bank], total: 1, page: 1, per_page: 50 } },
      'POST /api/v1/accounts/import': {
        status: 409,
        body: {
          type: 'about:blank',
          title: 'Conflict',
          status: 409,
          detail: 'accounts of the chart SKR04 exist already; the standard charts are not mixed',
        },
      },
    })
    renderPage(<Accounting />)
    await screen.findByText('Bank')
    fireEvent.click(screen.getByText('Kontenrahmen importieren'))
    fireEvent.click(await screen.findByText('Importieren'))
    expect(
      await screen.findByText(
        'Es gibt bereits Konten des Kontenrahmens SKR04. Standardkontenrahmen werden nicht gemischt.',
      ),
    ).toBeTruthy()
  })
})
