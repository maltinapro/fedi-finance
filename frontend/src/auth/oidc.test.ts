import { describe, expect, it } from 'vitest'
import clients from '../../../deploy/rauthy/bootstrap/clients.json'
import { ACCESS_TOKEN_RENEW_BEFORE_EXPIRY_SECONDS, safeReturnTo } from './oidc.ts'

describe('safeReturnTo', () => {
  it('keeps same-origin paths', () => {
    expect(safeReturnTo('/documents?x=1')).toBe('/documents?x=1')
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
  it('stays behind the earliest time Rauthy accepts the refresh token (nbf = access_exp - 150 s)', () => {
    const app = clients.find((client) => client.id === 'fedifinance-app')
    const lifetime = app?.access_token_lifetime ?? 0
    const renewAt = lifetime - ACCESS_TOKEN_RENEW_BEFORE_EXPIRY_SECONDS
    const refreshNotBefore = Math.min(lifetime - 150, lifetime * 0.7)
    expect(renewAt).toBeGreaterThan(refreshNotBefore)
  })
})
