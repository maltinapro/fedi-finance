import { ApiError } from '../../api/errors.ts'
import type { MessageKey } from '../../i18n/messages.ts'
import { describeError } from '../masterdata/formSupport.ts'

type Translate = (key: MessageKey, params?: Record<string, string | number>) => string

/** Posting failure: 409 = the company is not set up (yet or any more). */
export function describePostingError(error: unknown, t: Translate): string {
  if (error instanceof ApiError && error.status === 409) return t('journal.noCompanyText')
  return describeError(error, t)
}

/** Creating a rule: 409 = an active rule or an open proposal has this pattern already. */
export function describeCreateRuleError(error: unknown, t: Translate): string {
  if (error instanceof ApiError && error.status === 409) return t('rules.error.exists')
  return describeError(error, t)
}

/** Approve/reject/retire: 409 = decided meanwhile or an account is inactive. */
export function describeDecisionError(error: unknown, t: Translate): string {
  if (error instanceof ApiError && (error.status === 409 || error.status === 404)) {
    return t('rules.error.decision')
  }
  return describeError(error, t)
}
