// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import { fakeClient, problem, renderPage } from '../../testing.tsx'
import { Partners } from '../Partners.tsx'

const state = vi.hoisted(() => ({ client: null as unknown, permissions: [] as string[] }))
vi.mock('../../api/ApiProvider.tsx', () => ({ useApi: () => state.client }))
vi.mock('../../auth/Access.tsx', () => ({
  useAccess: () => ({ can: (...p: string[]) => p.some((x) => state.permissions.includes(x)) }),
  RequirePermission: ({ children }: { children: React.ReactNode }) => children,
}))

beforeAll(() => {
  // jsdom has no modal dialogs
  HTMLDialogElement.prototype.showModal = function showModal() {
    this.setAttribute('open', '')
  }
  HTMLDialogElement.prototype.close = function close() {
    this.removeAttribute('open')
  }
})

afterEach(() => {
  cleanup()
  state.client = null
  state.permissions = []
})

const stamp = '2026-03-01T10:00:00Z'
const link = (domain: string, linkState: string) => ({
  actor_url: `https://${domain}/actor`,
  domain,
  state: linkState,
  created_at: stamp,
  updated_at: stamp,
})
const company = {
  name: 'F2 AG',
  legal_form: 'ag',
  managing_directors: ['Ada Lovelace'],
  bank_accounts: [],
  version: 3,
  received_at: stamp,
}

/** A list the accept/reject/remove calls change, like the server does. */
function linkApi(initial: ReturnType<typeof link>[], extra: Parameters<typeof fakeClient>[0] = {}) {
  let links = initial
  const to = (linkState: string) => (o: { params?: Record<string, unknown> }) => {
    const { domain } = (o.params as { path: { domain: string } }).path
    links = links.map((l) => (l.domain === domain ? { ...l, state: linkState } : l))
    return { body: links.find((l) => l.domain === domain) }
  }
  return fakeClient({
    'GET /api/v1/federation/links': () => ({ body: { items: links } }),
    'GET /api/v1/partners': { body: { items: [], total: 0, page: 1, per_page: 100 } },
    'POST /api/v1/federation/links/{domain}/accept': to('linked'),
    'POST /api/v1/federation/links/{domain}/reject': to('rejected'),
    'POST /api/v1/federation/links/{domain}/remove': to('removed'),
    ...extra,
  })
}

function open(route = '/partners?tab=links') {
  state.permissions = ['masterdata.read', 'federation.manage']
  renderPage(<Partners />, { route })
}

describe('links tab', () => {
  it('is offered only with federation.manage, with the number of open requests', async () => {
    state.client = linkApi([link('f2.com', 'received'), link('f3.com', 'linked')])
    open('/partners')
    expect(await screen.findByRole('tab', { name: 'Verknüpfungen (1 offen)' })).toBeTruthy()
    cleanup()

    state.permissions = ['masterdata.read']
    state.client = linkApi([])
    renderPage(<Partners />, { route: '/partners?tab=links' })
    expect(screen.queryByRole('tab', { name: /Verknüpfungen/ })).toBeNull()
    expect(screen.getByRole('tab', { name: 'Kunden' }).getAttribute('aria-selected')).toBe('true')
  })

  it('lists links with state and filters by state', async () => {
    state.client = linkApi([link('f2.com', 'received'), link('f3.com', 'linked')])
    open()
    expect(
      await screen.findByText('Offene Anfragen: 1. Bitte annehmen oder ablehnen.'),
    ).toBeTruthy()
    const table = screen.getByRole('table')
    expect(within(table).getByText('f2.com')).toBeTruthy()
    expect(within(table).getByText('f3.com')).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: /^Verknüpft \(1\)/ }))
    expect(within(screen.getByRole('table')).queryByText('f2.com')).toBeNull()
    expect(within(screen.getByRole('table')).getByText('f3.com')).toBeTruthy()
  })

  it('accepts an incoming request and shows the new state', async () => {
    const api = linkApi([link('f2.com', 'received')])
    state.client = api
    open()
    fireEvent.click(await screen.findByRole('button', { name: 'Annehmen: f2.com' }))

    expect(await screen.findByText('Die Verknüpfung mit f2.com besteht jetzt.')).toBeTruthy()
    expect(api.POST).toHaveBeenCalledWith('/api/v1/federation/links/{domain}/accept', {
      params: { path: { domain: 'f2.com' } },
    })
    await waitFor(() => expect(screen.queryByText(/Offene Anfragen/)).toBeNull())
    expect(within(screen.getByRole('table')).getByText('Verknüpft')).toBeTruthy()
  })

  it('rejects an incoming request', async () => {
    const api = linkApi([link('f2.com', 'received')])
    state.client = api
    open()
    fireEvent.click(await screen.findByRole('button', { name: 'Ablehnen: f2.com' }))

    expect(await screen.findByText('Die Anfrage von f2.com wurde abgelehnt.')).toBeTruthy()
    expect(api.POST).toHaveBeenCalledWith('/api/v1/federation/links/{domain}/reject', {
      params: { path: { domain: 'f2.com' } },
    })
  })

  it('withdraws an own request without asking', async () => {
    const api = linkApi([link('f2.com', 'requested')])
    state.client = api
    open()
    fireEvent.click(await screen.findByRole('button', { name: 'Zurückziehen: f2.com' }))
    expect(await screen.findByText('Die Anfrage an f2.com wurde zurückgezogen.')).toBeTruthy()
  })

  it('asks for confirmation before it ends a link', async () => {
    const api = linkApi([link('f2.com', 'linked')])
    state.client = api
    open()
    fireEvent.click(await screen.findByRole('button', { name: 'Beenden: f2.com' }))
    expect(api.POST).not.toHaveBeenCalled()

    const dialog = screen.getByRole('dialog')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Abbrechen' }))
    expect(api.POST).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'Beenden: f2.com' }))
    fireEvent.click(
      within(screen.getByRole('dialog')).getByRole('button', { name: 'Verknüpfung beenden' }),
    )
    expect(await screen.findByText('Die Verknüpfung mit f2.com wurde beendet.')).toBeTruthy()
    expect(api.POST).toHaveBeenCalledWith('/api/v1/federation/links/{domain}/remove', {
      params: { path: { domain: 'f2.com' } },
    })
  })

  it.each([
    [502, /Zustellung fehlgeschlagen/],
    [429, /Zu viele Anfragen/],
  ])('says why a decision failed with status %i', async (status, message) => {
    state.client = linkApi([link('f2.com', 'received')], {
      'POST /api/v1/federation/links/{domain}/accept': problem(status),
    })
    open()
    fireEvent.click(await screen.findByRole('button', { name: 'Annehmen: f2.com' }))
    expect(await screen.findByText(message)).toBeTruthy()
    expect(within(screen.getByRole('table')).getByText('Anfrage erhalten')).toBeTruthy()
  })

  it('requests a link by the normalised domain', async () => {
    const api = linkApi([], {
      'POST /api/v1/federation/links': { status: 201, body: link('f2.com', 'requested') },
    })
    state.client = api
    open()
    await screen.findByText('Keine Verknüpfungen')
    fireEvent.click(screen.getByRole('button', { name: 'Anfrage senden' }))
    expect(api.POST).not.toHaveBeenCalled()

    fireEvent.change(screen.getByLabelText(/^Domain des Partners/), {
      target: { value: ' F2.com ' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Anfrage senden' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/federation/links', {
        body: { domain: 'f2.com' },
      }),
    )
    expect(await screen.findByText(/Die Anfrage an f2.com ist gesendet/)).toBeTruthy()
  })

  it('says so when the federation is switched off', async () => {
    state.client = fakeClient({})
    open()
    expect(
      await screen.findByText('Die Föderation ist auf dieser Instanz nicht aktiviert.'),
    ).toBeTruthy()
  })
})

describe('link detail', () => {
  it('shows the released master data and synchronises by hand', async () => {
    const api = linkApi([link('f2.com', 'linked')], {
      'GET /api/v1/federation/links/{domain}/company': { body: company },
      'POST /api/v1/federation/links/{domain}/sync': { body: { ...company, version: 4 } },
    })
    state.client = api
    open('/partners?tab=links&link=f2.com')

    expect(await screen.findByText('F2 AG')).toBeTruthy()
    expect(screen.getByText('Ada Lovelace')).toBeTruthy()
    expect(screen.getByText('3')).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: 'Jetzt abgleichen' }))
    expect(await screen.findByText('Der Abgleich mit f2.com ist abgeschlossen.')).toBeTruthy()
    expect(screen.getByText('4')).toBeTruthy()
  })

  it('decides on a request from a notification and returns to the list', async () => {
    state.client = linkApi([link('f2.com', 'received')])
    open('/partners?tab=links&link=f2.com')
    fireEvent.click(await screen.findByRole('button', { name: 'Annehmen: f2.com' }))
    expect(await screen.findByText('Die Verknüpfung mit f2.com besteht jetzt.')).toBeTruthy()
    expect(await screen.findByText('Freigegebene Stammdaten von f2.com')).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: 'Zurück zur Liste' }))
    expect(await screen.findByRole('table')).toBeTruthy()
  })

  it('says so for an unknown domain', async () => {
    state.client = linkApi([])
    open('/partners?tab=links&link=nobody.com')
    expect(await screen.findByText('Zu nobody.com gibt es keine Verknüpfung.')).toBeTruthy()
  })
})
