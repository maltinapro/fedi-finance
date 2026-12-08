import { describe, expect, it } from 'vitest'
import { formatDate, formatNumber } from './format.ts'

describe('formatDate', () => {
  it('formats plain dates the same in every time zone', () => {
    expect(formatDate('2026-12-08', 'de')).toBe('08.12.2026')
    expect(formatDate('2026-12-08', 'en')).toBe('Dec 8, 2026')
  })

  it('returns text that is not a date unchanged', () => {
    expect(formatDate('soon', 'de')).toBe('soon')
  })
})

describe('formatNumber', () => {
  it('uses the separators of the locale', () => {
    expect(formatNumber(1234.5, 'de')).toBe('1.234,5')
    expect(formatNumber(1234.5, 'en')).toBe('1,234.5')
  })
})
