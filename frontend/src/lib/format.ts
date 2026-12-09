import type { Locale } from '../i18n/messages.ts'

const DATE_ONLY = /^\d{4}-\d{2}-\d{2}$/

/** Formats an ISO date (`2026-12-08`) or timestamp for the locale; plain dates are not shifted by the time zone. */
export function formatDate(value: string, locale: Locale): string {
  const dateOnly = DATE_ONLY.test(value)
  const date = new Date(dateOnly ? `${value}T00:00:00Z` : value)
  if (Number.isNaN(date.getTime())) return value
  return new Intl.DateTimeFormat(locale, {
    dateStyle: 'medium',
    ...(dateOnly && { timeZone: 'UTC' }),
  }).format(date)
}

export function formatNumber(
  value: number,
  locale: Locale,
  options?: Intl.NumberFormatOptions,
): string {
  return new Intl.NumberFormat(locale, options).format(value)
}

/** Formats a timestamp with date and time for the locale (versions of one day stay distinguishable). */
export function formatDateTime(value: string, locale: Locale): string {
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return value
  return new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short' }).format(date)
}
