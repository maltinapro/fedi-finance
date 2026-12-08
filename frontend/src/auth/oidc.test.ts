import { describe, expect, it } from 'vitest'
import { safeReturnTo } from './oidc.ts'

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
