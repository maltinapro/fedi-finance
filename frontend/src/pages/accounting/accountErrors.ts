import { ApiError } from '../../api/errors.ts'
import type { MessageKey } from '../../i18n/messages.ts'
import { describeError } from '../masterdata/formSupport.ts'

type Translate = (key: MessageKey, params?: Record<string, string | number>) => string

/** The server reports accounting problems in English; the UI shows them in the interface language. */
export function describeAccountError(error: unknown, t: Translate): string {
  if (error instanceof ApiError) {
    if (error.status === 409) return t('accounts.error.exists')
    if (error.status === 404) return t('accounts.error.notFound')
  }
  return describeError(error, t)
}

/** Update failure: 409 = the account has postings, so its type cannot be changed. */
export function describeUpdateError(error: unknown, t: Translate): string {
  if (error instanceof ApiError && error.status === 409) return t('accounts.error.typeLocked')
  return describeAccountError(error, t)
}

/** Reset failure: 409 = accounts are used in postings and cannot be deleted. */
export function describeResetError(error: unknown, t: Translate): string {
  if (error instanceof ApiError && error.status === 409) return t('accounts.reset.inUse')
  return describeAccountError(error, t)
}

/** Import failure: 409 = accounts of the other standard chart exist (the server names it, e.g. "SKR04"). */
export function describeImportError(error: unknown, t: Translate): string {
  if (error instanceof ApiError && error.status === 409) {
    const chart = /SKR\d{2}/i.exec(error.message)?.[0]?.toUpperCase()
    return chart ? t('accounts.error.otherChart', { chart }) : t('accounts.error.otherChartAny')
  }
  return describeAccountError(error, t)
}
