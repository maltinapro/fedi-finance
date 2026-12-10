// @vitest-environment jsdom
import type { User, UserManager } from 'oidc-client-ts'
import { act, cleanup, render, screen, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { I18nProvider } from '../i18n/I18nProvider.tsx'
import { AuthProvider, MAX_SESSION_SECONDS, sessionTooOld, useAuth } from './AuthProvider.tsx'
import { RequireAuth } from './RequireAuth.tsx'

afterEach(cleanup)

const USER = { expired: false, expires_in: 3600 } as unknown as User

/** Minimal UserManager; `signoutRedirect` behaves like the real one: it removes the user, then leaves the page. */
function fakeManager(user: User | null) {
  const unloaded = new Set<() => void>()
  const manager = {
    settings: { authority: 'https://id.example.com/auth/v1' },
    events: {
      addUserLoaded: () => undefined,
      removeUserLoaded: () => undefined,
      addUserUnloaded: (callback: () => void) => unloaded.add(callback),
      removeUserUnloaded: (callback: () => void) => unloaded.delete(callback),
      addSilentRenewError: () => undefined,
      removeSilentRenewError: () => undefined,
    },
    getUser: vi.fn(async () => user),
    removeUser: vi.fn(async () => undefined),
    signinRedirect: vi.fn(async () => undefined),
    signoutRedirect: vi.fn(async () => {
      unloaded.forEach((callback) => callback())
    }),
  }
  return manager
}

function LogoutButton() {
  const { logout } = useAuth()
  return <button onClick={() => void logout()}>out</button>
}

function setup(manager: ReturnType<typeof fakeManager>) {
  render(
    <I18nProvider initial="en">
      <AuthProvider manager={manager as unknown as UserManager}>
        <RequireAuth>
          <LogoutButton />
        </RequireAuth>
      </AuthProvider>
    </I18nProvider>,
  )
}

describe('AuthProvider', () => {
  it('sends anonymous visitors to the login', async () => {
    const manager = fakeManager(null)
    setup(manager)
    await waitFor(() => expect(manager.signinRedirect).toHaveBeenCalledTimes(1))
  })

  it('does not start a new login while it signs out', async () => {
    const manager = fakeManager(USER)
    setup(manager)
    const button = await screen.findByRole('button', { name: 'out' })
    await act(async () => button.click())
    expect(manager.signoutRedirect).toHaveBeenCalledTimes(1)
    await screen.findByText('Redirecting to sign-in …')
    expect(manager.signinRedirect).not.toHaveBeenCalled()
  })

  it('shows the error page when the sign-out fails', async () => {
    const manager = fakeManager(USER)
    manager.signoutRedirect.mockRejectedValueOnce(new Error('offline'))
    setup(manager)
    const button = await screen.findByRole('button', { name: 'out' })
    await act(async () => button.click())
    await screen.findByText('Sign-in failed')
  })

  it('ends a session whose sign-in is older than the maximum session', async () => {
    const signedIn = Date.now() / 1000 - MAX_SESSION_SECONDS - 60
    const manager = fakeManager({ ...USER, profile: { auth_time: signedIn } } as unknown as User)
    setup(manager)
    await waitFor(() => expect(manager.signinRedirect).toHaveBeenCalledTimes(1))
    expect(manager.removeUser).toHaveBeenCalled()
  })

  it('keeps younger sessions and users without auth_time', () => {
    const now = 1_800_000_000
    const user = (authTime?: number) => ({ profile: { auth_time: authTime } }) as unknown as User
    expect(sessionTooOld(user(now - MAX_SESSION_SECONDS + 60), now)).toBe(false)
    expect(sessionTooOld(user(undefined), now)).toBe(false)
    expect(sessionTooOld(user(now - MAX_SESSION_SECONDS - 1), now)).toBe(true)
  })
})
