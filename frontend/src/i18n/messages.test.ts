import { describe, expect, it } from 'vitest'
import { isLocale, translate } from './messages.ts'

describe('translate', () => {
  it('returns the text of the language', () => {
    expect(translate('de', 'nav.documents')).toBe('Belege')
    expect(translate('en', 'nav.documents')).toBe('Documents')
  })

  it('fills in parameters and keeps unknown placeholders', () => {
    expect(translate('en', 'home.welcome', { name: 'Ada' })).toBe('Welcome, Ada')
    expect(translate('en', 'home.welcome')).toBe('Welcome, {name}')
  })

  it('recognizes supported languages', () => {
    expect(isLocale('de')).toBe(true)
    expect(isLocale('fr')).toBe(false)
    expect(isLocale(null)).toBe(false)
  })
})
