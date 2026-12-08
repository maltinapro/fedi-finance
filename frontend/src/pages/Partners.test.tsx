// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fakeClient, renderPage } from '../testing.tsx'
import { Partners } from './Partners.tsx'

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

const meta = { version: 2, valid_from: '2026-03-01T10:00:00Z', valid_to: null, changed_by: 'ada' }
const acme = {
  ...meta,
  id: 'p1',
  name: 'Acme GmbH',
  number: 'K-1',
  customer: true,
  supplier: false,
  archived: false,
  email: 'info@acme.test',
  address: { country: 'DE', city: 'Berlin' },
  contacts: [],
}
const widget = {
  ...meta,
  id: 'a1',
  name: 'Widget',
  unit: 'Stk',
  unit_price: '12.3400',
  tax_rate: '19',
  archived: false,
}

function api() {
  return fakeClient({
    'GET /api/v1/partners': (o) => ({
      body: { items: [acme], total: 1, page: 1, per_page: 25, query: o.params },
    }),
    'PUT /api/v1/partners/{id}': { body: acme },
    'GET /api/v1/partners/{id}/history': {
      body: [{ ...acme, version: 1, valid_to: '2026-03-01T10:00:00Z', changed_by: 'bob' }, acme],
    },
    'GET /api/v1/partners/{id}': { body: acme },
    'GET /api/v1/vat-checks': { body: [] },
    'GET /api/v1/partners/export': { body: new Blob(['name\nAcme']) },
    'POST /api/v1/partners/import': (o) => ({
      body: {
        created: 1,
        duplicates: 1,
        errors: 1,
        dry_run: (o.body as { dry_run: boolean }).dry_run,
        ignored_columns: ['foo'],
        rows: [
          { line: 2, name: 'Neu', status: 'created', errors: [] },
          {
            line: 3,
            name: 'Doppelt',
            status: 'duplicate',
            duplicate_reason: 'number',
            duplicate_of_line: 2,
            errors: [],
          },
          {
            line: 4,
            name: '',
            status: 'error',
            errors: [{ field: 'email', message: 'Ungültige E-Mail' }],
          },
        ],
      },
    }),
    'GET /api/v1/articles': { body: { items: [widget], total: 1, page: 1, per_page: 25 } },
  })
}

beforeEach(() => {
  state.permissions = ['masterdata.read', 'masterdata.write']
  state.client = api()
})
afterEach(cleanup)

const client = () => state.client as ReturnType<typeof api>

describe('Partners page', () => {
  it('lists customers with the kind filter and the default paging', async () => {
    renderPage(<Partners />, { route: '/partners' })
    expect(await screen.findByText('Acme GmbH')).toBeTruthy()
    expect(client().GET).toHaveBeenCalledWith(
      '/api/v1/partners',
      expect.objectContaining({
        params: {
          query: expect.objectContaining({ kind: 'customer', page: 1, per_page: 25 }),
        },
      }),
    )
    expect(screen.getByRole('tab', { name: 'Kunden' }).getAttribute('aria-selected')).toBe('true')
  })

  it('switches to suppliers and articles with the tab', async () => {
    renderPage(<Partners />, { route: '/partners' })
    await screen.findByText('Acme GmbH')
    fireEvent.click(screen.getByRole('tab', { name: 'Lieferanten' }))
    await waitFor(() =>
      expect(client().GET).toHaveBeenCalledWith(
        '/api/v1/partners',
        expect.objectContaining({
          params: { query: expect.objectContaining({ kind: 'supplier' }) },
        }),
      ),
    )
    fireEvent.click(screen.getByRole('tab', { name: 'Artikel' }))
    expect(await screen.findByText('Widget')).toBeTruthy()
    expect(screen.getByText('12,3400')).toBeTruthy()
    expect(screen.getByText('19 %')).toBeTruthy()
  })

  it('searches on the server and can include archived entries', async () => {
    renderPage(<Partners />, { route: '/partners' })
    await screen.findByText('Acme GmbH')
    fireEvent.change(screen.getByLabelText('Partner suchen'), { target: { value: 'acm' } })
    await waitFor(() =>
      expect(client().GET).toHaveBeenCalledWith(
        '/api/v1/partners',
        expect.objectContaining({
          params: { query: expect.objectContaining({ search: 'acm', page: 1 }) },
        }),
      ),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Archivierte anzeigen' }))
    await waitFor(() =>
      expect(client().GET).toHaveBeenCalledWith(
        '/api/v1/partners',
        expect.objectContaining({
          params: { query: expect.objectContaining({ include_archived: true }) },
        }),
      ),
    )
  })

  it('archives a partner with a PUT of its full data', async () => {
    renderPage(<Partners />, { route: '/partners' })
    await screen.findByText('Acme GmbH')
    fireEvent.click(screen.getByRole('button', { name: 'Archivieren: Acme GmbH' }))
    await waitFor(() => expect(client().PUT).toHaveBeenCalled())
    const [path, options = {}] = client().PUT.mock.calls[0]!
    expect(path).toBe('/api/v1/partners/{id}')
    expect(options.params).toEqual({ path: { id: 'p1' } })
    expect(options.body).toMatchObject({ name: 'Acme GmbH', archived: true, customer: true })
    expect(options.body).not.toHaveProperty('version')
    expect(options.body).not.toHaveProperty('id')
    expect(await screen.findByText('Archiviert.')).toBeTruthy()
  })

  it('shows the version history with validity and author', async () => {
    renderPage(<Partners />, { route: '/partners' })
    await screen.findByText('Acme GmbH')
    fireEvent.click(screen.getByRole('button', { name: 'Verlauf: Acme GmbH' }))
    const table = await screen.findByRole('table')
    const rows = within(table).getAllByRole('row')
    expect(rows).toHaveLength(3)
    expect(within(rows[1]!).getByText(/aktuell/)).toBeTruthy()
    expect(within(table).getByText('bob')).toBeTruthy()
    expect(within(table).getByText('ada')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Zurück zur Liste' }))
    expect(await screen.findByText('Acme GmbH')).toBeTruthy()
  })

  it('opens the create form for writers', async () => {
    renderPage(<Partners />, { route: '/partners?tab=suppliers' })
    fireEvent.click(await screen.findByRole('button', { name: 'Partner anlegen' }))
    expect(screen.getByRole('heading', { name: 'Partner anlegen' })).toBeTruthy()
    expect((screen.getByLabelText('Lieferant') as HTMLInputElement).checked).toBe(true)
  })

  it('offers readers only read-only views', async () => {
    state.permissions = ['masterdata.read']
    renderPage(<Partners />, { route: '/partners' })
    await screen.findByText('Acme GmbH')
    expect(screen.queryByRole('button', { name: 'Partner anlegen' })).toBeNull()
    expect(screen.queryByRole('button', { name: /Archivieren/ })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Ansehen: Acme GmbH' }))
    expect(screen.queryByRole('button', { name: 'Speichern' })).toBeNull()
    expect(screen.getByText('Du hast nur Lesezugriff auf diese Daten.')).toBeTruthy()
  })

  it('shows a retry when the list cannot be loaded', async () => {
    state.client = fakeClient({ 'GET /api/v1/partners': { status: 500 } })
    renderPage(<Partners />, { route: '/partners' })
    expect(await screen.findByText('Liste nicht ladbar')).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Erneut laden' })).toBeTruthy()
  })

  it('shows the forbidden state without masterdata.read', () => {
    state.permissions = []
    renderPage(<Partners />, { route: '/partners' })
    expect(screen.getByText('Kein Zugriff')).toBeTruthy()
  })

  describe('CSV import and export', () => {
    it('previews the CSV per row and imports after confirmation', async () => {
      renderPage(<Partners />, { route: '/partners' })
      fireEvent.click(await screen.findByRole('button', { name: 'CSV importieren' }))
      const file = new File(['name;email\nNeu;x'], 'p.csv', { type: 'text/csv' })
      fireEvent.change(screen.getByLabelText(/CSV-Datei/), { target: { files: [file] } })
      const preview = screen.getByRole('button', { name: /Vorschau/ })
      await waitFor(() => expect((preview as HTMLButtonElement).disabled).toBe(false))
      fireEvent.click(preview)

      expect(await screen.findByText('Doppelt')).toBeTruthy()
      expect(screen.getByText('Ungültige E-Mail', { exact: false })).toBeTruthy()
      expect(screen.getByText(/foo/)).toBeTruthy()
      expect(client().POST.mock.calls[0]?.[1]?.body).toEqual({
        csv: 'name;email\nNeu;x',
        dry_run: true,
      })

      fireEvent.click(screen.getByRole('button', { name: /Import durchführen/ }))
      await waitFor(() => expect(client().POST).toHaveBeenCalledTimes(2))
      expect(client().POST.mock.calls[1]?.[1]?.body).toMatchObject({ dry_run: false })
    })

    it('has no import for readers', async () => {
      state.permissions = ['masterdata.read']
      renderPage(<Partners />, { route: '/partners' })
      await screen.findByText('Acme GmbH')
      expect(screen.queryByRole('button', { name: 'CSV importieren' })).toBeNull()
      expect(screen.getByRole('button', { name: 'CSV exportieren' })).toBeTruthy()
    })

    it('downloads the export as a file', async () => {
      const create = vi.fn(() => 'blob:x')
      const revoke = vi.fn()
      vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: create, revokeObjectURL: revoke }))
      const click = vi
        .spyOn(HTMLAnchorElement.prototype, 'click')
        .mockImplementation(() => undefined)
      renderPage(<Partners />, { route: '/partners' })
      fireEvent.click(await screen.findByRole('button', { name: 'CSV exportieren' }))
      await waitFor(() => expect(click).toHaveBeenCalled())
      expect(client().GET).toHaveBeenCalledWith(
        '/api/v1/partners/export',
        expect.objectContaining({ parseAs: 'blob' }),
      )
      expect(create).toHaveBeenCalled()
      expect(revoke).toHaveBeenCalledWith('blob:x')
      click.mockRestore()
      vi.unstubAllGlobals()
    })
  })

  it('opens a single partner from ?partner= and returns to the tabs', async () => {
    renderPage(<Partners />, { route: '/partners?partner=p1' })
    expect(await screen.findByDisplayValue('Acme GmbH')).toBeTruthy()
    expect(screen.queryByRole('tab', { name: 'Kunden' })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Abbrechen' }))
    expect(await screen.findByRole('tab', { name: 'Kunden' })).toBeTruthy()
  })
})
