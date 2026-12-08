/**
 * Decimal amounts are strings (as in the API), never floating point numbers. This module parses, adds, compares and
 * formats them exactly with integer arithmetic on the smallest unit.
 */

export interface Decimal {
  /** Value times 10^scale. */
  units: bigint
  /** Number of decimal places. */
  scale: number
}

const DECIMAL = /^([+-]?)(\d+)(?:\.(\d+))?$/

export function parseDecimal(value: string): Decimal {
  const match = DECIMAL.exec(value.trim())
  if (!match) throw new RangeError(`Not a decimal number: "${value}"`)
  const [, sign, integer, fraction = ''] = match
  const units = BigInt(integer + fraction)
  return { units: sign === '-' ? -units : units, scale: fraction.length }
}

export function decimalToString({ units, scale }: Decimal): string {
  const negative = units < 0n
  const digits = (negative ? -units : units).toString().padStart(scale + 1, '0')
  const integer = digits.slice(0, digits.length - scale)
  const fraction = digits.slice(digits.length - scale)
  return `${negative ? '-' : ''}${integer}${scale > 0 ? `.${fraction}` : ''}`
}

function rescale(decimal: Decimal, scale: number): bigint {
  return decimal.units * 10n ** BigInt(scale - decimal.scale)
}

export function addDecimal(a: string, b: string): string {
  const x = parseDecimal(a)
  const y = parseDecimal(b)
  const scale = Math.max(x.scale, y.scale)
  return decimalToString({ units: rescale(x, scale) + rescale(y, scale), scale })
}

export function compareDecimal(a: string, b: string): number {
  const x = parseDecimal(a)
  const y = parseDecimal(b)
  const scale = Math.max(x.scale, y.scale)
  const diff = rescale(x, scale) - rescale(y, scale)
  return diff < 0n ? -1 : diff > 0n ? 1 : 0
}

/**
 * Formats a decimal string as currency for the locale (e.g. `1.234,50 €` with a no-break space in German). The string
 * goes to `Intl.NumberFormat` as is (string decimals are exact), so no floating point rounding is involved.
 */
export function formatMoney(value: string, currency: string, locale: string): string {
  return new Intl.NumberFormat(locale, { style: 'currency', currency }).format(
    decimalToString(parseDecimal(value)) as `${number}`,
  )
}

/**
 * Parses what a person types into an amount field (`1.234,50` in German, `1,234.50` in English; the thousands
 * separator is optional) into a canonical decimal string (`1234.50`), or `null` if it is not a valid amount.
 */
export function parseAmountInput(input: string, locale: string): string | null {
  const german = locale.toLowerCase().startsWith('de')
  const [group, decimal] = german ? ['.', ','] : [',', '.']
  const text = input.replace(/[\s\u00a0]/g, '')
  const grouped = new RegExp(`^[+-]?\\d{1,3}(\\${group}\\d{3})+(\\${decimal}\\d+)?$`)
  const plain = new RegExp(`^[+-]?\\d+(\\${decimal}\\d+)?$`)
  if (!grouped.test(text) && !plain.test(text)) return null
  return text.split(group).join('').replace(decimal, '.').replace(/^\+/, '')
}

/** Amount with a fixed number of decimal places in the notation of the locale, without currency symbol. */
export function formatDecimal(value: string, locale: string, fractionDigits = 2): string {
  return new Intl.NumberFormat(locale, {
    minimumFractionDigits: fractionDigits,
    maximumFractionDigits: fractionDigits,
  }).format(decimalToString(parseDecimal(value)) as `${number}`)
}
