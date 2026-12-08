// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { I18nProvider } from '../i18n/I18nProvider.tsx'
import { Shell } from './Shell.tsx'
import { ThemeProvider } from './ThemeProvider.tsx'

const identity = vi.hoisted(() => ({
  current: null as null | { roles: string[]; permissions: string[] },
}))
const logout = vi.hoisted(() => vi.fn())
const tenant = vi.hoisted(() => ({ displayName: 'Acme GmbH' as string | null }))
const inbox = vi.hoisted(() => ({
  items: [] as Record<string, unknown>[],
  post: vi.fn(),
}))

vi.mock('../api/ApiProvider.tsx', () => ({
  useApi: () => ({
    GET: (path: string) =>
      Promise.resolve({
        data:
          path === '/api/v1/notifications'
            ? {
                items: inbox.items,
                page: 1,
                per_page: 20,
                total: inbox.items.length,
                unread: inbox.items.filter((item) => !item.read).length,
              }
            : { display_name: tenant.displayName },
        response: new Response(),
      }),
    POST: (path: string, options?: unknown) => {
      inbox.post(path, options)
      return Promise.resolve({ data: undefined, response: new Response(null, { status: 204 }) })
    },
  }),
}))

vi.mock('../auth/AuthProvider.tsx', () => ({ useAuth: () => ({ logout }) }))
vi.mock('../auth/Access.tsx', async () => {
  const { accessOf } = await import('../auth/permissions.ts')
  return {
    useAccess: () => ({
      me: { subject: 'u1', name: 'Ada Lovelace', ...identity.current },
      ...accessOf(identity.current!),
    }),
  }
})

function Where() {
  const location = useLocation()
  return <p data-testid="where">{location.pathname + location.search}</p>
}

function renderShell(roles: string[], permissions: string[]) {
  identity.current = { roles, permissions }
  return render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <I18nProvider initial="de">
        <ThemeProvider>
          <MemoryRouter initialEntries={['/documents']}>
            <Routes>
              <Route element={<Shell />}>
                <Route path="documents" element={<h1>Seite</h1>} />
                <Route path="partners" element={<Where />} />
              </Route>
            </Routes>
          </MemoryRouter>
        </ThemeProvider>
      </I18nProvider>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  tenant.displayName = 'Acme GmbH'
  inbox.items = []
  inbox.post.mockClear()
  localStorage.clear()
  document.documentElement.removeAttribute('data-theme')
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }))
})

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

describe('Shell', () => {
  it('shows only the destinations the permissions allow', () => {
    renderShell(['reader'], ['documents.read'])
    const nav = screen.getByRole('navigation', { name: 'Hauptnavigation' })
    expect(
      within(nav)
        .getAllByRole('link')
        .map((a) => a.textContent),
    ).toEqual(['Start', 'Belege', 'Mehr'])
  })

  it('marks the current destination', () => {
    renderShell(['reader'], ['documents.read'])
    expect(screen.getByRole('link', { name: 'Belege' }).getAttribute('aria-current')).toBe('page')
    expect(screen.getByRole('link', { name: 'Start' }).getAttribute('aria-current')).toBeNull()
  })

  it('renders the page and has a skip link to it', () => {
    renderShell([], [])
    expect(screen.getByRole('heading', { name: 'Seite' })).toBeTruthy()
    expect(screen.getByText('Zum Inhalt springen').getAttribute('href')).toBe('#main')
  })

  it('switches language and theme and stores the choices', () => {
    renderShell(['owner'], [])
    fireEvent.click(screen.getByRole('button', { name: 'English' }))
    expect(document.documentElement.lang).toBe('en')
    expect(localStorage.getItem('fedifinance.lang')).toBe('en')
    expect(screen.getByRole('link', { name: 'Home' })).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: 'Dark' }))
    expect(document.documentElement.dataset.theme).toBe('dark')
    expect(localStorage.getItem('fedifinance.theme')).toBe('dark')

    fireEvent.click(screen.getByRole('button', { name: 'System' }))
    expect(document.documentElement.dataset.theme).toBe('light')
    expect(localStorage.getItem('fedifinance.theme')).toBeNull()
  })

  it('shows the user with the roles and signs out', () => {
    renderShell(['owner', 'offline_access'], [])
    expect(screen.getByText('Ada Lovelace')).toBeTruthy()
    expect(screen.getByText(/Inhaber/)).toBeTruthy()
    expect(screen.queryByText(/offline_access/)).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Abmelden' }))
    expect(logout).toHaveBeenCalled()
  })

  it('shows the tenant name in the menu and falls back to the product name', async () => {
    renderShell([], [])
    expect(await screen.findByText('Acme GmbH')).toBeTruthy()
    cleanup()

    tenant.displayName = null
    renderShell([], [])
    const caption = screen.getByText('Mandant')
    expect(caption.parentElement?.textContent).toContain('FediFinance')
  })

  describe('notification bell', () => {
    const item = (id: string, overrides = {}) => ({
      id,
      kind: 'vat_check.invalid',
      title: 'VAT ID invalid',
      read: false,
      entity_type: 'partner',
      entity_id: 'p1',
      created_at: '2026-03-01T10:00:00Z',
      ...overrides,
    })

    it('shows the unread count and the items by kind with a title fallback', async () => {
      inbox.items = [
        item('n1'),
        item('n2', { kind: 'other.kind', title: 'Etwas Neues' }),
        item('n3', { read: true }),
      ]
      renderShell([], [])
      const bell = await screen.findByRole('button', {
        name: /Benachrichtigungen öffnen \(2 ungelesen\)/,
      })
      expect(bell.textContent).toBe('2')
      fireEvent.click(bell)
      const panel = screen.getByRole('region', { name: 'Benachrichtigungen' })
      expect(within(panel).getAllByText('Die USt-IdNr. eines Partners ist ungültig.')).toHaveLength(
        2,
      )
      expect(within(panel).getByText('Etwas Neues')).toBeTruthy()
      fireEvent.keyDown(document, { key: 'Escape' })
      expect(screen.queryByRole('region', { name: 'Benachrichtigungen' })).toBeNull()
    })

    it('has no badge without unread items and says so when empty', async () => {
      renderShell([], [])
      const bell = await screen.findByRole('button', { name: 'Benachrichtigungen öffnen' })
      expect(bell.textContent).toBe('')
      fireEvent.click(bell)
      expect(screen.getByText('Keine Benachrichtigungen.')).toBeTruthy()
    })

    it('marks an item read and opens the partner', async () => {
      inbox.items = [item('n1')]
      renderShell([], [])
      fireEvent.click(await screen.findByRole('button', { name: /Benachrichtigungen öffnen/ }))
      fireEvent.click(screen.getByRole('button', { name: /Die USt-IdNr\./ }))
      await waitFor(() =>
        expect(inbox.post).toHaveBeenCalledWith('/api/v1/notifications/{id}/read', {
          params: { path: { id: 'n1' } },
        }),
      )
      expect(screen.getByTestId('where').textContent).toBe('/partners?partner=p1')
    })

    it('marks everything read', async () => {
      inbox.items = [item('n1'), item('n2')]
      renderShell([], [])
      fireEvent.click(await screen.findByRole('button', { name: /Benachrichtigungen öffnen/ }))
      fireEvent.click(screen.getByRole('button', { name: 'Alle als gelesen markieren' }))
      await waitFor(() =>
        expect(inbox.post).toHaveBeenCalledWith('/api/v1/notifications/read-all', undefined),
      )
    })
  })
})
