import { describe, expect, it } from 'vitest'
import {
  addDecimal,
  compareDecimal,
  decimalToString,
  formatDecimal,
  formatMoney,
  parseAmountInput,
  parseDecimal,
} from './money.ts'

describe('decimal arithmetic', () => {
  it('parses and prints without losing digits', () => {
    expect(decimalToString(parseDecimal('12345678901234567890.123'))).toBe(
      '12345678901234567890.123',
    )
    expect(decimalToString(parseDecimal('-0.05'))).toBe('-0.05')
    expect(() => parseDecimal('1,5')).toThrow(RangeError)
    expect(() => parseDecimal('')).toThrow(RangeError)
  })

  it('adds exactly (no floating point error)', () => {
    expect(addDecimal('0.1', '0.2')).toBe('0.3')
    expect(addDecimal('10', '-0.01')).toBe('9.99')
    expect(addDecimal('-0.5', '0.5')).toBe('0.0')
  })

  it('compares across different scales', () => {
    expect(compareDecimal('1.10', '1.1')).toBe(0)
    expect(compareDecimal('-2', '1')).toBe(-1)
    expect(compareDecimal('100.01', '100')).toBe(1)
  })
})

describe('formatting', () => {
  it('formats currency per locale', () => {
    expect(formatMoney('1234.5', 'EUR', 'de')).toBe('1.234,50\u00a0€')
    expect(formatMoney('1234.5', 'EUR', 'en')).toBe('€1,234.50')
  })

  it('formats a decimal with fixed places and stays exact for large values', () => {
    expect(formatDecimal('1234.5', 'de')).toBe('1.234,50')
    expect(formatDecimal('9007199254740993.01', 'en')).toBe('9,007,199,254,740,993.01')
  })
})

describe('parseAmountInput', () => {
  it('reads the German notation', () => {
    expect(parseAmountInput('1.234,50', 'de')).toBe('1234.50')
    expect(parseAmountInput('1234,5', 'de')).toBe('1234.5')
    expect(parseAmountInput(' -12 ', 'de')).toBe('-12')
    expect(parseAmountInput('+7,00', 'de')).toBe('7.00')
  })

  it('reads the English notation', () => {
    expect(parseAmountInput('1,234.50', 'en')).toBe('1234.50')
    expect(parseAmountInput('0.5', 'en-GB')).toBe('0.5')
  })

  it('rejects everything else', () => {
    for (const bad of ['', 'abc', '1,2,3', '12.34.56', '1.23,4.5', '1e3', '--1', '1.2345,5']) {
      expect(parseAmountInput(bad, 'de'), bad).toBeNull()
    }
    expect(parseAmountInput('1.234,50', 'en')).toBeNull()
  })
})
