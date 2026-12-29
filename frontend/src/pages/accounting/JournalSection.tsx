import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { Link } from 'react-router'
import { useApi } from '../../api/ApiProvider.tsx'
import { ApiError } from '../../api/errors.ts'
import { fetchCompany } from '../../api/masterdata.ts'
import {
  FISCAL_YEAR_KEY,
  getFiscalYear,
  listPostings,
  POSTINGS_KEY,
  RULES_KEY,
  type Posting,
} from '../../api/postings.ts'
import { useAccess } from '../../auth/Access.tsx'
import { Button, EmptyState, Snackbar } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { addDecimal } from '../../lib/money.ts'
import { DataTable, type Column } from '../../ui/DataTable.tsx'
import { HelpLink } from '../../ui/HelpLink.tsx'
import { Pagination } from '../../ui/Pagination.tsx'
import { SelectField } from '../../ui/SelectField.tsx'
import { PostingForm } from './PostingForm.tsx'

const PER_PAGE = 25
/** Fiscal years offered before the current one (retention of ten years, § 147 AO). */
const PAST_YEARS = 9

const debitSum = (posting: Posting) =>
  posting.lines
    .filter((line) => line.side === 'debit')
    .reduce((sum, line) => addDecimal(sum, line.amount), '0.00')

/**
 * The journal (E06-02): postings of a fiscal year or period, newest first, and the form for new entries
 * (`bookings.write`). Entries are never changed or deleted.
 */
export function JournalSection() {
  const { t, formatDate, formatMoney } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const canWrite = can('bookings.write')
  const queryClient = useQueryClient()
  const [creating, setCreating] = useState(false)
  /** `null` = the current fiscal year. */
  const [year, setYear] = useState<number | null>(null)
  const [period, setPeriod] = useState('')
  const [page, setPage] = useState(1)
  const [notice, setNotice] = useState<string | null>(null)

  const current = useQuery({
    queryKey: [...FISCAL_YEAR_KEY, 'current'],
    queryFn: ({ signal }) => getFiscalYear(api, undefined, signal),
  })
  const other = useQuery({
    queryKey: [...FISCAL_YEAR_KEY, year],
    queryFn: ({ signal }) => getFiscalYear(api, year ?? undefined, signal),
    enabled: year !== null,
  })
  const company = useQuery({
    queryKey: ['company'],
    queryFn: ({ signal }) => fetchCompany(api, signal),
  })
  const currency = company.data?.currency ?? 'EUR'

  const selectedYear = year ?? current.data?.year
  const periods = (year === null ? current.data : other.data)?.periods ?? []
  const params = {
    fiscal_year: selectedYear,
    period: period === '' ? undefined : Number(period),
    page,
    per_page: PER_PAGE,
  }
  const list = useQuery({
    queryKey: [...POSTINGS_KEY, params],
    queryFn: ({ signal }) => listPostings(api, params, signal),
    placeholderData: keepPreviousData,
    enabled: selectedYear !== undefined && !creating,
  })

  if (current.isError && current.error instanceof ApiError && current.error.status === 409) {
    return (
      <EmptyState icon="articles" title={t('journal.noCompany')} text={t('journal.noCompanyText')}>
        <Link to="/setup">{t('journal.toSetup')}</Link>
      </EmptyState>
    )
  }

  if (creating) {
    return (
      <PostingForm
        currency={currency}
        onCancel={() => setCreating(false)}
        onPosted={(posting) => {
          void queryClient.invalidateQueries({ queryKey: POSTINGS_KEY })
          // Posting can lead to a new rule proposal.
          void queryClient.invalidateQueries({ queryKey: RULES_KEY })
          setNotice(t('journal.posted', { number: posting.number, year: posting.fiscal_year }))
          setYear(posting.fiscal_year === current.data?.year ? null : posting.fiscal_year)
          setPeriod('')
          setPage(1)
          setCreating(false)
        }}
      />
    )
  }

  const columns: Column<Posting>[] = [
    { key: 'number', header: t('journal.col.number'), cell: (p) => p.number },
    { key: 'date', header: t('field.bookingDate'), cell: (p) => formatDate(p.booking_date) },
    { key: 'reference', header: t('field.voucherNumber'), cell: (p) => p.reference },
    {
      key: 'text',
      header: t('field.bookingText'),
      cell: (p) => (
        <div>
          {p.text}
          {p.counterparty && <span className="journal-detail">{p.counterparty}</span>}
          {p.rule_followed !== undefined && p.rule_followed !== null && (
            <span className="journal-detail">
              {t(p.rule_followed ? 'journal.byRule' : 'journal.againstRule')}
            </span>
          )}
        </div>
      ),
    },
    {
      key: 'lines',
      header: t('field.postingLines'),
      cell: (p) => (
        <ul className="journal-lines">
          {p.lines.map((line, index) => (
            <li key={index}>
              {t(line.side === 'debit' ? 'journal.debit' : 'journal.credit')} {line.account}{' '}
              {line.account_name}: {formatMoney(line.amount, currency)}
            </li>
          ))}
        </ul>
      ),
    },
    {
      key: 'amount',
      header: t('field.amount'),
      numeric: true,
      cell: (p) => formatMoney(debitSum(p), currency),
    },
  ]

  const thisYear = current.data?.year
  const years =
    thisYear === undefined
      ? []
      : Array.from({ length: PAST_YEARS + 2 }, (_, index) => thisYear + 1 - index)

  return (
    <>
      <h2>{t('journal.title')}</h2>
      <p className="page-lead">
        {t('journal.lead')} <HelpLink topic="journal" label={t('journal.title')} />
      </p>
      <div className="list-tools">
        <SelectField
          label={t('journal.fiscalYear')}
          name="fiscal-year"
          help="fiscal-year"
          options={years.map((value) => ({ value: String(value), label: String(value) }))}
          value={selectedYear === undefined ? '' : String(selectedYear)}
          onChange={(value) => {
            setYear(Number(value) === thisYear ? null : Number(value))
            setPeriod('')
            setPage(1)
          }}
        />
        <SelectField
          label={t('journal.period')}
          name="period"
          placeholder={t('journal.allPeriods')}
          options={periods.map((p) => ({
            value: String(p.period),
            label: `${p.period}: ${formatDate(p.start)} – ${formatDate(p.end)}`,
          }))}
          value={period}
          onChange={(value) => {
            setPeriod(value)
            setPage(1)
          }}
        />
        {canWrite && <Button onClick={() => setCreating(true)}>{t('journal.new')}</Button>}
      </div>
      {current.isError || list.isError ? (
        <EmptyState tone="error" title={t('list.failedTitle')} text={t('list.failedText')}>
          <Button onClick={() => void (current.isError ? current.refetch() : list.refetch())}>
            {t('list.retry')}
          </Button>
        </EmptyState>
      ) : list.isPending ? (
        <EmptyState tone="loading" title={t('list.loading')} />
      ) : list.data.total === 0 ? (
        <EmptyState
          icon="articles"
          title={t('journal.empty')}
          text={t(canWrite ? 'journal.emptyText' : 'journal.emptyReadOnly')}
        />
      ) : (
        <>
          <div className="journal-table">
            <DataTable
              caption={t('journal.caption')}
              columns={columns}
              rows={list.data.items}
              rowKey={(p) => p.id}
            />
          </div>
          <Pagination page={page} perPage={PER_PAGE} total={list.data.total} onPage={setPage} />
        </>
      )}
      <Snackbar open={notice !== null} onClose={() => setNotice(null)}>
        {notice}
      </Snackbar>
    </>
  )
}
