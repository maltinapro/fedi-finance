import { describe, expect, it } from 'vitest'
import { ACCESS_TOKEN_RENEW_BEFORE_EXPIRY_SECONDS, safeReturnTo } from './oidc.ts'

describe('safeReturnTo', () => {
  it('keeps same-origin paths', () => {
    expect(safeReturnTo('/documents?x=1')).toBe('/documents?x=1')
    expect(safeReturnTo('/help/accounts#name')).toBe('/help/accounts#name')
  })

  it('falls back to the start page for everything else', () => {
    for (const bad of [
      'https://evil.example',
      '//evil.example',
      '/\\evil.example',
      'documents',
      '',
      null,
      3,
    ]) {
      expect(safeReturnTo(bad), String(bad)).toBe('/')
    }
  })

  it('never returns to the callback itself', () => {
    expect(safeReturnTo('/auth/callback?code=1')).toBe('/')
  })
})

describe('token renewal', () => {
  // `access_token_lifetime` of `fedifinance-app` in deploy/rauthy/bootstrap/clients.json (outside the image build
  // context, so it is repeated here; the Rauthy integration test checks the real refresh-token `nbf`)
  const ACCESS_TOKEN_LIFETIME_SECONDS = 300

  it('stays behind the earliest time Rauthy accepts the refresh token (nbf = access_exp - 150 s)', () => {
    const renewAt = ACCESS_TOKEN_LIFETIME_SECONDS - ACCESS_TOKEN_RENEW_BEFORE_EXPIRY_SECONDS
    const refreshNotBefore = Math.min(
      ACCESS_TOKEN_LIFETIME_SECONDS - 150,
      ACCESS_TOKEN_LIFETIME_SECONDS * 0.7,
    )
    expect(renewAt).toBeGreaterThan(refreshNotBefore)
  })
})
