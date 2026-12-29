import { useQuery } from '@tanstack/react-query'
import { useEffect, useRef, useState } from 'react'
import { ACCOUNTS_KEY, listActiveAccounts } from '../../api/accounts.ts'
import { useApi } from '../../api/ApiProvider.tsx'
import {
  createPosting,
  matchRule,
  RULES_KEY,
  type Posting,
  type PostingRule,
  type PostingSide,
} from '../../api/postings.ts'
import { Banner, Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { addDecimal, compareDecimal } from '../../lib/money.ts'
import { ComboboxField } from '../../ui/ComboboxField.tsx'
import { ErrorSummary, focusField } from '../../ui/ErrorSummary.tsx'
import { MoneyField } from '../../ui/MoneyField.tsx'
import { SelectField } from '../../ui/SelectField.tsx'
import { TextField } from '../../ui/TextField.tsx'
import { issuesOf, textOrNull, useSaveForm } from '../masterdata/formSupport.ts'
import { describePostingError } from './postingErrors.ts'

/** Limits of the API (`backend/crates/api/src/postings.rs`). */
const MAX_LINES = 100
const MAX_REFERENCE = 64
const MAX_TEXT = 200
/** A positive amount with at most two decimal places. */
const AMOUNT = /^\d+(\.\d{1,2})?$/
const MATCH_DELAY_MS = 300

interface LineDraft {
  id: number
  account: string
  side: PostingSide
  amount: string
}

const validAmount = (amount: string) => AMOUNT.test(amount) && compareDecimal(amount, '0') > 0

/** Sum of the valid amounts of one side. */
function sideTotal(lines: readonly LineDraft[], side: PostingSide): string {
  return lines
    .filter((line) => line.side === side && validAmount(line.amount))
    .reduce((sum, line) => addDecimal(sum, line.amount), '0.00')
}

/** The line with the largest amount of a side (the first on a tie), as the classification sees it. */
function mainLine(lines: readonly LineDraft[], side: PostingSide): LineDraft | undefined {
  const value = (line: LineDraft) => (validAmount(line.amount) ? line.amount : '0')
  return lines
    .filter((line) => line.side === side)
    .reduce<LineDraft | undefined>(
      (best, line) => (!best || compareDecimal(value(line), value(best)) > 0 ? line : best),
      undefined,
    )
}

/** Local date as `YYYY-MM-DD`. */
function today(): string {
  const now = new Date()
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`
}

interface Props {
  currency: string
  onPosted: (posting: Posting) => void
  onCancel: () => void
}

/**
 * New journal entry (E06-02): voucher data and at least one debit and one credit line with equal sums. The rule engine
 * suggests the accounts of an approved rule; the person decides. Posted entries cannot be changed.
 */
export function PostingForm({ currency, onPosted, onCancel }: Props) {
  const { t, formatMoney } = useI18n()
  const api = useApi()
  const nextId = useRef(2)
  const [date, setDate] = useState(today)
  const [reference, setReference] = useState('')
  const [counterparty, setCounterparty] = useState('')
  const [text, setText] = useState('')
  const [lines, setLines] = useState<LineDraft[]>([
    { id: 0, account: '', side: 'debit', amount: '' },
    { id: 1, account: '', side: 'credit', amount: '' },
  ])

  const accounts = useQuery({
    queryKey: [...ACCOUNTS_KEY, 'active'],
    queryFn: ({ signal }) => listActiveAccounts(api, signal),
  })
  const options = (accounts.data ?? []).map((a) => ({
    value: a.number,
    label: `${a.number} ${a.name}`,
  }))

  const [subject, setSubject] = useState({ text: '', counterparty: '' })
  useEffect(() => {
    const timer = window.setTimeout(
      () => setSubject({ text: text.trim(), counterparty: counterparty.trim() }),
      MATCH_DELAY_MS,
    )
    return () => window.clearTimeout(timer)
  }, [text, counterparty])
  const match = useQuery({
    queryKey: [...RULES_KEY, 'match', subject],
    queryFn: ({ signal }) =>
      matchRule(
        api,
        { text: subject.text, counterparty: subject.counterparty || undefined },
        signal,
      ),
    enabled: subject.text !== '' || subject.counterparty !== '',
  })
  const rule = match.data?.rule ?? null

  const update = (id: number, change: Partial<LineDraft>) =>
    setLines((current) => current.map((line) => (line.id === id ? { ...line, ...change } : line)))
  const applyRule = (suggestion: PostingRule) => {
    let next = lines
    for (const [side, account] of [
      ['debit', suggestion.debit_account],
      ['credit', suggestion.credit_account],
    ] as const) {
      const main = mainLine(next, side)
      next = main
        ? next.map((line) => (line.id === main.id ? { ...line, account } : line))
        : [...next, { id: nextId.current++, account, side, amount: '' }]
    }
    setLines(next)
  }
  const addLine = () => {
    const id = nextId.current++
    setLines((current) => {
      const side = current.some((line) => line.side === 'credit') ? 'debit' : 'credit'
      return [...current, { id, account: '', side, amount: '' }]
    })
  }

  const debit = sideTotal(lines, 'debit')
  const credit = sideTotal(lines, 'credit')
  const difference = addDecimal(debit, `-${credit}`)

  const form = useSaveForm({
    validate: () => {
      const errors: Record<string, string> = {}
      const required = t('form.requiredError')
      if (date === '') errors.booking_date = required
      if (reference.trim() === '') errors.reference = required
      if (text.trim() === '') errors.text = required
      lines.forEach((line, index) => {
        if (line.account === '') errors[`lines[${index}].account`] = required
        if (line.amount === '') errors[`lines[${index}].amount`] = required
        else if (!validAmount(line.amount))
          errors[`lines[${index}].amount`] = t('journal.amountInvalid')
      })
      const debits = lines.filter((line) => line.side === 'debit')
      const credits = lines.filter((line) => line.side === 'credit')
      if (debits.length === 0 || credits.length === 0) errors.lines = t('journal.missingSide')
      else if (lines.every((line) => line.account !== '' && validAmount(line.amount))) {
        const both = debits.find((d) => credits.some((c) => c.account === d.account))
        if (both) errors.lines = t('journal.sameAccount', { account: both.account })
        else if (compareDecimal(debit, credit) !== 0) errors.lines = t('journal.unbalanced')
      }
      return errors
    },
    build: () => ({
      booking_date: date,
      reference: reference.trim(),
      text: text.trim(),
      counterparty: textOrNull(counterparty),
      lines: lines.map(({ account, side, amount }) => ({ account, side, amount })),
    }),
    save: (body) => createPosting(api, body),
    onSaved: onPosted,
    describe: (error) => describePostingError(error, t),
  })
  const { errors } = form

  // The button of the removed line had the focus: hand it to the line that took its place.
  const removedAt = useRef<number | null>(null)
  useEffect(() => {
    if (removedAt.current === null) return
    focusField(`lines[${Math.min(removedAt.current, lines.length - 1)}]`)
    removedAt.current = null
  }, [lines])
  const removeLine = (id: number, index: number) => {
    removedAt.current = index
    setLines((current) => current.filter((line) => line.id !== id))
    form.itemRemoved('lines', index)
  }

  const ruleApplied =
    rule !== null &&
    mainLine(lines, 'debit')?.account === rule.debit_account &&
    mainLine(lines, 'credit')?.account === rule.credit_account

  return (
    <form onSubmit={form.submit} noValidate>
      <h2>{t('journal.newTitle')}</h2>
      <p className="page-lead">{t('journal.newLead')}</p>
      <ErrorSummary issues={issuesOf(errors, t)} />
      {form.failure && <Banner tone="error">{form.failure}</Banner>}
      {accounts.isError && <Banner tone="error">{t('journal.accountsFailed')}</Banner>}
      <fieldset className="form-set" disabled={form.pending}>
        <Card>
          <div className="form-grid">
            <TextField
              label={t('field.bookingDate')}
              name="booking_date"
              type="date"
              help="booking-date"
              required
              value={date}
              error={errors.booking_date}
              onChange={(e) => setDate(e.target.value)}
            />
            <TextField
              label={t('field.voucherNumber')}
              name="reference"
              help="voucher-number"
              required
              maxLength={MAX_REFERENCE}
              value={reference}
              error={errors.reference}
              onChange={(e) => setReference(e.target.value)}
            />
            <TextField
              label={t('field.counterparty')}
              name="counterparty"
              help="counterparty"
              maxLength={MAX_TEXT}
              value={counterparty}
              error={errors.counterparty}
              onChange={(e) => setCounterparty(e.target.value)}
            />
            <TextField
              label={t('field.bookingText')}
              name="text"
              help="booking-text"
              required
              maxLength={MAX_TEXT}
              value={text}
              error={errors.text}
              onChange={(e) => setText(e.target.value)}
            />
          </div>
        </Card>
        {rule && (
          <Banner>
            <p>
              {t(ruleApplied ? 'journal.ruleApplied' : 'journal.ruleSuggestion', {
                pattern: rule.pattern,
                debit: `${rule.debit_account} ${rule.debit_name}`,
                credit: `${rule.credit_account} ${rule.credit_name}`,
              })}
            </p>
            {!ruleApplied && (
              <Button variant="tonal" onClick={() => applyRule(rule)}>
                {t('journal.applyRule')}
              </Button>
            )}
          </Banner>
        )}
        <Card>
          <h3>{t('field.postingLines')}</h3>
          {lines.map((line, index) => (
            <fieldset
              key={line.id}
              className="form-item posting-line"
              data-field={`lines[${index}]`}
              tabIndex={-1}
            >
              <legend className="sr-only">{t('field.postingLine', { n: index + 1 })}</legend>
              <ComboboxField
                label={t('field.account')}
                name={`lines[${index}].account`}
                help={index === 0 ? 'posting-account' : undefined}
                required
                placeholder={t('journal.accountSearch')}
                options={options}
                value={line.account}
                error={errors[`lines[${index}].account`]}
                onChange={(account) => update(line.id, { account })}
              />
              <SelectField
                label={t('field.side')}
                name={`lines[${index}].side`}
                help={index === 0 ? 'posting-side' : undefined}
                options={[
                  { value: 'debit', label: t('journal.debit') },
                  { value: 'credit', label: t('journal.credit') },
                ]}
                value={line.side}
                onChange={(side) => update(line.id, { side: side as PostingSide })}
              />
              <MoneyField
                label={t('field.amount')}
                name={`lines[${index}].amount`}
                help={index === 0 ? 'posting-amount' : undefined}
                required
                value={line.amount}
                error={errors[`lines[${index}].amount`]}
                onChange={(amount) => update(line.id, { amount })}
              />
              <Button
                variant="text"
                label={t('action.removeItem', { item: t('field.postingLine', { n: index + 1 }) })}
                disabled={lines.length === 1}
                onClick={() => removeLine(line.id, index)}
              >
                {t('action.remove')}
              </Button>
            </fieldset>
          ))}
          <Button variant="tonal" disabled={lines.length >= MAX_LINES} onClick={addLine}>
            {t('journal.addLine')}
          </Button>
          <p className="posting-totals" data-field="lines" tabIndex={-1} aria-live="polite">
            {t('journal.totals', {
              debit: formatMoney(debit, currency),
              credit: formatMoney(credit, currency),
              difference: formatMoney(difference, currency),
            })}
          </p>
          {errors.lines && <p className="field-error">{errors.lines}</p>}
        </Card>
      </fieldset>
      <div className="form-actions">
        <Button type="submit" disabled={form.pending}>
          {t(form.pending ? 'action.saving' : 'journal.post')}
        </Button>
        <Button variant="text" onClick={onCancel}>
          {t('action.cancel')}
        </Button>
      </div>
    </form>
  )
}
