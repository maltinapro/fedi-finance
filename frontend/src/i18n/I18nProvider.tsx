import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from 'react'
import { formatDate, formatDateTime, formatNumber } from '../lib/format.ts'
import { formatMoney } from '../lib/money.ts'
import { isLocale, translate, type Locale, type MessageKey } from './messages.ts'

export const LANGUAGE_STORAGE_KEY = 'fedifinance.lang'

/**
 * Hands the language to Rauthy's login and account pages: Rauthy reads the cookie `locale` (same site as the app;
 * in production even the same origin). A functional cookie without personal data.
 */
export function shareLocale(locale: Locale): void {
  document.cookie = `locale=${locale};Path=/;SameSite=Lax;Max-Age=31536000`
}

/** Stored choice, else the browser language (German is the default for everything but English). */
export function initialLocale(): Locale {
  try {
    const stored = localStorage.getItem(LANGUAGE_STORAGE_KEY)
    if (isLocale(stored)) return stored
  } catch {
    // storage not available: use the browser language
  }
  return typeof navigator !== 'undefined' && navigator.language.toLowerCase().startsWith('en')
    ? 'en'
    : 'de'
}

interface I18n {
  locale: Locale
  setLocale: (locale: Locale) => void
  t: (key: MessageKey, params?: Record<string, string | number>) => string
  formatDate: (value: string) => string
  formatDateTime: (value: string) => string
  formatNumber: (value: number, options?: Intl.NumberFormatOptions) => string
  formatMoney: (value: string, currency?: string) => string
}

const I18nContext = createContext<I18n | null>(null)

export function I18nProvider({ children, initial }: { children: ReactNode; initial?: Locale }) {
  const [locale, setLocaleState] = useState<Locale>(initial ?? initialLocale)

  useEffect(() => {
    document.documentElement.lang = locale
    shareLocale(locale)
  }, [locale])

  const setLocale = useCallback((next: Locale) => {
    setLocaleState(next)
    try {
      localStorage.setItem(LANGUAGE_STORAGE_KEY, next)
    } catch {
      // the preference just is not persisted
    }
  }, [])

  const value = useMemo<I18n>(
    () => ({
      locale,
      setLocale,
      t: (key, params) => translate(locale, key, params),
      formatDate: (date) => formatDate(date, locale),
      formatDateTime: (date) => formatDateTime(date, locale),
      formatNumber: (number, options) => formatNumber(number, locale, options),
      formatMoney: (amount, currency = 'EUR') => formatMoney(amount, currency, locale),
    }),
    [locale, setLocale],
  )
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>
}

export function useI18n(): I18n {
  const value = useContext(I18nContext)
  if (!value) throw new Error('useI18n needs an <I18nProvider>')
  return value
}
