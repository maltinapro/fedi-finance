import type { User, UserManager } from 'oidc-client-ts'
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import { accountUrlOf, safeReturnTo } from './oidc.ts'

export type AuthStatus = 'loading' | 'unauthenticated' | 'authenticated' | 'signing-out' | 'error'

export interface Auth {
  status: AuthStatus
  user: User | null
  error: Error | null
  /** Starts the login at the identity provider (Rauthy) and returns to `returnTo` (a same-origin path). */
  login: (returnTo?: string) => Promise<void>
  /** Ends the session at the identity provider and returns to the signed-out page. */
  logout: () => Promise<void>
  /** Current access token, renewed first when it is about to expire; `null` when not signed in. */
  getAccessToken: () => Promise<string | null>
  /** Completes the redirect from the identity provider; resolves to the path to continue at. */
  completeLogin: () => Promise<string>
  /** Account page of the identity provider (password, MFA, passkeys, sessions). */
  accountUrl: string
}

const AuthContext = createContext<Auth | null>(null)

// The authorization code can be redeemed once; React StrictMode runs effects twice in development.
const callbacks = new Map<string, Promise<User>>()

export function AuthProvider({ manager, children }: { manager: UserManager; children: ReactNode }) {
  const [status, setStatus] = useState<AuthStatus>('loading')
  const [user, setUser] = useState<User | null>(null)
  const [error, setError] = useState<Error | null>(null)
  // `signoutRedirect` removes the user first; without this the guard would start a new login before Rauthy is left.
  const signingOut = useRef(false)

  useEffect(() => {
    let active = true
    const accept = (next: User | null) => {
      if (!active || signingOut.current) return
      setUser(next)
      setStatus(next && !next.expired ? 'authenticated' : 'unauthenticated')
    }
    const onLoaded = (next: User) => accept(next)
    const onGone = () => accept(null)
    manager.events.addUserLoaded(onLoaded)
    manager.events.addUserUnloaded(onGone)
    manager.events.addSilentRenewError(onGone)
    manager.getUser().then(accept, (cause: unknown) => {
      if (!active) return
      setError(cause instanceof Error ? cause : new Error(String(cause)))
      setStatus('error')
    })
    return () => {
      active = false
      manager.events.removeUserLoaded(onLoaded)
      manager.events.removeUserUnloaded(onGone)
      manager.events.removeSilentRenewError(onGone)
    }
  }, [manager])

  const login = useCallback(
    async (returnTo = '/') => {
      if (signingOut.current) return
      try {
        await manager.signinRedirect({ state: { returnTo: safeReturnTo(returnTo) } })
      } catch (cause) {
        setError(cause instanceof Error ? cause : new Error(String(cause)))
        setStatus('error')
      }
    },
    [manager],
  )

  const logout = useCallback(async () => {
    signingOut.current = true
    setStatus('signing-out')
    try {
      await manager.signoutRedirect()
    } catch (cause) {
      signingOut.current = false
      setError(cause instanceof Error ? cause : new Error(String(cause)))
      setStatus('error')
    }
  }, [manager])

  const getAccessToken = useCallback(async () => {
    let current = await manager.getUser()
    if (current?.expired || (current?.expires_in !== undefined && current.expires_in < 10)) {
      try {
        current = await manager.signinSilent()
      } catch {
        current = null
      }
    }
    return current?.access_token ?? null
  }, [manager])

  const completeLogin = useCallback(async () => {
    const key = window.location.href
    let pending = callbacks.get(key)
    if (!pending) {
      pending = manager.signinRedirectCallback()
      callbacks.set(key, pending)
    }
    const signedIn = await pending
    return safeReturnTo((signedIn.state as { returnTo?: unknown } | undefined)?.returnTo)
  }, [manager])

  const accountUrl = accountUrlOf(manager.settings.authority)
  const value = useMemo<Auth>(
    () => ({ status, user, error, login, logout, getAccessToken, completeLogin, accountUrl }),
    [status, user, error, login, logout, getAccessToken, completeLogin, accountUrl],
  )
  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>
}

export function useAuth(): Auth {
  const value = useContext(AuthContext)
  if (!value) throw new Error('useAuth needs an <AuthProvider>')
  return value
}
