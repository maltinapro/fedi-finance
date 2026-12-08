// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { I18nProvider } from '../i18n/I18nProvider.tsx'
import { Shell } from './Shell.tsx'
import { ThemeProvider } from './ThemeProvider.tsx'

const identity = vi.hoisted(() => ({
  current: null as null | { roles: string[]; permissions: string[] },
}))
const logout = vi.hoisted(() => vi.fn())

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

function renderShell(roles: string[], permissions: string[]) {
  identity.current = { roles, permissions }
  return render(
    <I18nProvider initial="de">
      <ThemeProvider>
        <MemoryRouter initialEntries={['/documents']}>
          <Routes>
            <Route element={<Shell />}>
              <Route path="documents" element={<h1>Seite</h1>} />
            </Route>
          </Routes>
        </MemoryRouter>
      </ThemeProvider>
    </I18nProvider>,
  )
}

beforeEach(() => {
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
})
