import { InMemoryWebStorage, UserManager, WebStorageStateStore } from 'oidc-client-ts'
import type { AppConfig } from '../config.ts'

export const CALLBACK_PATH = '/auth/callback'
export const SIGNED_OUT_PATH = '/signed-out'

/**
 * OIDC client for the tenant's Rauthy: Authorization Code + PKCE (S256), public client.
 *
 * Tokens live in memory only (never in localStorage/sessionStorage), so a script injected into the page cannot read
 * them from storage and nothing survives the tab. A reload therefore signs in again – silently, through the SSO session
 * of Rauthy. Only the short-lived login state (PKCE verifier, return path) is kept in sessionStorage during the
 * redirect. Access tokens are renewed with the refresh token (no iframe).
 */
export function createUserManager(
  config: AppConfig,
  origin: string = window.location.origin,
): UserManager {
  return new UserManager({
    authority: config.authority,
    client_id: config.clientId,
    redirect_uri: origin + CALLBACK_PATH,
    post_logout_redirect_uri: origin + SIGNED_OUT_PATH,
    response_type: 'code',
    scope: 'openid profile email',
    userStore: new WebStorageStateStore({ store: new InMemoryWebStorage() }),
    stateStore: new WebStorageStateStore({ store: window.sessionStorage }),
    automaticSilentRenew: true,
    monitorSession: false,
  })
}

/** Account page of Rauthy (password, MFA, passkeys, sessions) below the issuer, e.g. `…/auth/v1/account`. */
export function accountUrlOf(authority: string): string {
  return authority.replace(/\/+$/, '') + '/account'
}

/** Where to go after the login: only same-origin paths, never an external URL (open-redirect protection). */
export function safeReturnTo(value: unknown): string {
  return typeof value === 'string' && /^\/(?![/\\])/.test(value) && !value.startsWith(CALLBACK_PATH)
    ? value
    : '/'
}
