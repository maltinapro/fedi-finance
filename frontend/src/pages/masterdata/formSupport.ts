import { useMutation } from '@tanstack/react-query'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { ApiError, NetworkError } from '../../api/errors.ts'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import type { MessageKey } from '../../i18n/messages.ts'
import { focusField, type FieldIssue } from '../../ui/ErrorSummary.tsx'

type Translate = (key: MessageKey, params?: Record<string, string | number>) => string

const LABELS: Record<string, MessageKey> = {
  name: 'field.name',
  email: 'field.email',
  phone: 'field.phone',
  vat_id: 'field.vatId',
  number: 'field.number',
  notes: 'field.notes',
  buyer_reference: 'field.buyerReference',
  e_invoice_profile: 'field.eInvoiceProfile',
  payment_terms_days: 'field.paymentTermsDays',
  domain: 'field.domain',
  customer: 'field.customer',
  supplier: 'field.supplier',
  contacts: 'field.contacts',
  role: 'field.role',
  street: 'field.street',
  postal_code: 'field.postalCode',
  city: 'field.city',
  country: 'field.country',
  sku: 'field.sku',
  description: 'field.description',
  unit: 'field.unit',
  unit_price: 'field.unitPrice',
  tax_rate: 'field.taxRate',
  revenue_account: 'field.revenueAccount',
  legal_form: 'field.legalForm',
  website: 'field.website',
  tax_number: 'field.taxNumber',
  register_court: 'field.registerCourt',
  register_number: 'field.registerNumber',
  managing_directors: 'field.managingDirectors',
  bank_accounts: 'field.bankAccounts',
  iban: 'field.iban',
  bic: 'field.bic',
  account_holder: 'field.accountHolder',
  bank_name: 'field.bankName',
  fiscal_year_start_month: 'field.fiscalYearStartMonth',
  currency: 'field.currency',
  design: 'field.design',
  accent_color: 'field.accentColor',
  font: 'field.font',
  intro_text: 'field.introText',
  closing_text: 'field.closingText',
  footer_text: 'field.footerText',
  tax_mode: 'field.taxMode',
  chart_of_accounts: 'field.chartOfAccounts',
  vat_period: 'field.vatPeriod',
  onboarding_completed: 'field.onboardingCompleted',
  address: 'field.address',
  register: 'field.register',
  type: 'field.accountType',
  chart: 'field.chartOfAccounts',
  booking_date: 'field.bookingDate',
  reference: 'field.voucherNumber',
  counterparty: 'field.counterparty',
  text: 'field.bookingText',
  lines: 'field.postingLines',
  account: 'field.account',
  side: 'field.side',
  amount: 'field.amount',
  pattern: 'field.pattern',
  debit_account: 'field.debitAccount',
  credit_account: 'field.creditAccount',
}

const ITEM_LABELS: Record<string, MessageKey> = {
  contacts: 'field.contact',
  managing_directors: 'field.managingDirector',
  bank_accounts: 'field.bankAccount',
  lines: 'field.postingLine',
}

const PATH = /^(\w+)\[(\d+)\](?:\.(\w+))?$/

/** Visible label of an API field path such as `contacts[0].email` ("Ansprechpartner 1: E-Mail"). */
export function fieldLabel(field: string, t: Translate): string {
  const item = PATH.exec(field)
  if (item) {
    const [, list = '', index = '0', leaf] = item
    const label = ITEM_LABELS[list]
    const prefix = label ? t(label, { n: Number(index) + 1 }) : list
    return leaf ? `${prefix}: ${leafLabel(leaf, t)}` : prefix
  }
  return leafLabel(field.split('.').pop() ?? field, t)
}

function leafLabel(leaf: string, t: Translate): string {
  const key = LABELS[leaf]
  return key ? t(key) : leaf
}

export function issuesOf(errors: Record<string, string>, t: Translate): FieldIssue[] {
  return Object.entries(errors).map(([field, message]) => ({
    field,
    label: fieldLabel(field, t),
    message,
  }))
}

/**
 * Errors after an entry of a list was removed: its own errors and the one of the whole list go away, those of the
 * following entries move up with them.
 */
export function withoutItem(
  errors: Record<string, string>,
  list: string,
  index: number,
): Record<string, string> {
  const kept: Record<string, string> = {}
  for (const [field, message] of Object.entries(errors)) {
    const item = PATH.exec(field)
    if (field === list) continue
    if (item?.[1] !== list) {
      kept[field] = message
      continue
    }
    const position = Number(item[2])
    if (position === index) continue
    const moved = position > index ? position - 1 : position
    kept[`${list}[${moved}]${item[3] ? `.${item[3]}` : ''}`] = message
  }
  return kept
}

/** Message for a failed request that has no field errors. */
export function describeError(error: unknown, t: Translate): string {
  if (error instanceof NetworkError) return t('error.network')
  if (error instanceof ApiError) {
    return error.status === 429 ? t('error.rateLimited') : error.message
  }
  return t('error.unexpected')
}

interface SaveForm<Body, Result> {
  /** Client-side checks: field path to message; empty if everything is fine. */
  validate: () => Record<string, string>
  build: () => Body
  save: (body: Body) => Promise<Result>
  onSaved: (result: Result) => void
  /** Message for a failure without field errors; defaults to `describeError`. */
  describe?: (error: unknown) => string
}

/**
 * Submit handling of the master data forms: client-side checks first, then the request; 422 field errors of the
 * server end up next to the fields (and in the error summary), other failures in a banner message.
 */
export function useSaveForm<Body, Result>({
  validate,
  build,
  save,
  onSaved,
  describe,
}: SaveForm<Body, Result>) {
  const { t } = useI18n()
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [failure, setFailure] = useState<string | null>(null)
  const mutation = useMutation({ mutationFn: save })

  /** Only a failed submit moves the focus, not the removal of a list entry. */
  const focusFirst = useRef(false)

  useEffect(() => {
    if (!focusFirst.current) return
    focusFirst.current = false
    const first = Object.keys(errors)[0]
    if (first) focusField(first)
  }, [errors])

  const report = (found: Record<string, string>) => {
    focusFirst.current = true
    setErrors(found)
  }

  const submit = (event: FormEvent) => {
    event.preventDefault()
    const local = validate()
    report(local)
    setFailure(null)
    if (Object.keys(local).length > 0) return
    mutation.mutate(build(), {
      onSuccess: onSaved,
      onError: (error) => {
        const fields = error instanceof ApiError ? error.fieldErrors() : {}
        if (Object.keys(fields).length > 0) report(fields)
        else setFailure(describe ? describe(error) : describeError(error, t))
      },
    })
  }

  /** Call this when an entry of a list is removed from the form. */
  const itemRemoved = (list: string, index: number) =>
    setErrors((current) => withoutItem(current, list, index))

  return { errors, failure, itemRemoved, submit, pending: mutation.isPending }
}

/** Trimmed text, or `null` if it is empty (the API treats both the same, but `null` is explicit). */
export function textOrNull(value: string): string | null {
  const trimmed = value.trim()
  return trimmed === '' ? null : trimmed
}
