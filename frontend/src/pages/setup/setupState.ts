import type { Company, LegalForm } from '../../api/masterdata.ts'

/** The steps of the setup wizard (E04-02), in order. */
export const SETUP_STEPS = ['company', 'tax', 'bank', 'import', 'summary'] as const
export type SetupStep = (typeof SETUP_STEPS)[number]

export const OPTIONAL_STEPS: ReadonlySet<SetupStep> = new Set(['bank', 'import'])

/** sessionStorage flag set by "Später einrichten": no redirect to the wizard for the rest of the browser session. */
export const SETUP_DEFERRED_KEY = 'fedifinance.setup.deferred'

export function isSetupDeferred(): boolean {
  try {
    return sessionStorage.getItem(SETUP_DEFERRED_KEY) === '1'
  } catch {
    return false
  }
}

export function deferSetup(): void {
  try {
    sessionStorage.setItem(SETUP_DEFERRED_KEY, '1')
  } catch {
    // Without storage the redirect simply happens again after the next login.
  }
}

// The start page redirects at most once per app load (i.e. once after login), not on every visit.
let redirected = false

export function setupRedirectDone(): boolean {
  return redirected
}

export function markSetupRedirected(): void {
  redirected = true
}

/** For tests only. */
export function resetSetupRedirect(): void {
  redirected = false
}

/** Is the company missing or its setup not marked as completed? */
export function needsSetup(company: Company | null | undefined): boolean {
  return company?.tax?.onboarding_completed !== true
}

/** Legal forms entered in the commercial register (mirrors `features.register_details` of the backend). */
const REGISTER_FORMS: ReadonlySet<LegalForm> = new Set(['ohg', 'kg', 'ug', 'gmbh'])

export function needsRegister(legalForm: LegalForm): boolean {
  return REGISTER_FORMS.has(legalForm)
}

/** Is the tax profile complete enough for bookkeeping (chart of accounts, VAT period for regular taxation)? */
export function taxProfileComplete(company: Company | null): boolean {
  const tax = company?.tax
  if (!tax?.chart_of_accounts) return false
  return (tax.tax_mode ?? 'regular') === 'small_business' || Boolean(tax.vat_period)
}

/**
 * Index of the first incomplete mandatory step; optional steps never count as incomplete, so a company with a
 * complete tax profile starts at the summary. It is also the furthest step that can be opened.
 */
export function firstOpenStep(company: Company | null): number {
  if (company === null) return SETUP_STEPS.indexOf('company')
  if (!taxProfileComplete(company)) return SETUP_STEPS.indexOf('tax')
  return SETUP_STEPS.indexOf('summary')
}
