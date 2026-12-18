import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useMemo, useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import {
  ACCOUNT_KINDS,
  ACCOUNTS_KEY,
  listAccounts,
  updateAccount,
  type Account,
  type AccountKind,
} from '../../api/accounts.ts'
import { useAccess } from '../../auth/Access.tsx'
import { Banner, Button, Chip, EmptyState, FilterChip, Snackbar } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { DataTable, type Column } from '../../ui/DataTable.tsx'
import { Pagination } from '../../ui/Pagination.tsx'
import { HelpLink } from '../../ui/HelpLink.tsx'
import { SelectField } from '../../ui/SelectField.tsx'
import { TextField } from '../../ui/TextField.tsx'
import { describeAccountError } from './accountErrors.ts'
import { AccountForm } from './AccountForm.tsx'
import { ImportChartCard } from './ImportChartCard.tsx'
import { ResetChartCard } from './ResetChartCard.tsx'

const PER_PAGE = 50
const SEARCH_DELAY_MS = 300

type View = { type: 'list' } | { type: 'form'; account: Account | null }

/**
 * The chart of accounts (E06-01): searchable, filterable, paginated table with create/edit form, deactivate/
 * reactivate (accounts are only deleted by resetting the whole chart while nothing is posted) and the import of SKR 03/04. Writes need `bookings.write`.
 */
export function AccountsSection() {
  const { t } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const canWrite = can('bookings.write')
  const queryClient = useQueryClient()
  const [view, setView] = useState<View>({ type: 'list' })
  const [importing, setImporting] = useState(false)
  const [resetting, setResetting] = useState(false)
  const [searchInput, setSearchInput] = useState('')
  const [search, setSearch] = useState('')
  const [kind, setKind] = useState<AccountKind | ''>('')
  const [includeInactive, setIncludeInactive] = useState(false)
  const [page, setPage] = useState(1)
  const [notice, setNotice] = useState<string | null>(null)

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setSearch((current) => {
        if (current !== searchInput) setPage(1)
        return searchInput
      })
    }, SEARCH_DELAY_MS)
    return () => window.clearTimeout(timer)
  }, [searchInput])

  const params = useMemo(
    () => ({
      search,
      type: kind === '' ? undefined : kind,
      include_inactive: includeInactive,
      page,
      per_page: PER_PAGE,
    }),
    [search, kind, includeInactive, page],
  )
  const list = useQuery({
    queryKey: [...ACCOUNTS_KEY, 'list', params],
    queryFn: ({ signal }) => listAccounts(api, params, signal),
    placeholderData: keepPreviousData,
    enabled: view.type === 'list',
  })

  const toggle = useMutation({
    mutationFn: (account: Account) =>
      updateAccount(api, account.number, {
        name: account.name,
        type: account.type,
        active: !account.active,
      }),
    onSuccess: (_, account) => {
      void queryClient.invalidateQueries({ queryKey: ACCOUNTS_KEY })
      setNotice(t(account.active ? 'accounts.deactivated' : 'accounts.reactivated'))
    },
  })

  const closeForm = (saved: boolean) => {
    if (saved) {
      void queryClient.invalidateQueries({ queryKey: ACCOUNTS_KEY })
      setNotice(t('form.saved'))
    }
    setView({ type: 'list' })
  }

  if (view.type === 'form') {
    return (
      <AccountForm
        account={view.account}
        readOnly={!canWrite}
        onSaved={() => closeForm(true)}
        onCancel={() => closeForm(false)}
      />
    )
  }

  const columns: Column<Account>[] = [
    {
      key: 'number',
      header: t('field.accountNumber'),
      cell: (a) => a.number,
      sortValue: (a) => a.number,
    },
    { key: 'name', header: t('field.name'), cell: (a) => a.name, sortValue: (a) => a.name },
    {
      key: 'type',
      header: t('field.accountType'),
      cell: (a) => t(`accounts.type.${a.type}`),
      sortValue: (a) => t(`accounts.type.${a.type}`),
    },
    {
      key: 'chart',
      header: t('field.chartOfAccounts'),
      cell: (a) => (a.chart ? t(`chart.${a.chart}`) : t('accounts.custom')),
    },
    {
      key: 'status',
      header: t('partners.col.status'),
      cell: (a) => <Chip kind="status">{t(a.active ? 'list.active' : 'accounts.inactive')}</Chip>,
    },
    {
      key: 'actions',
      header: t('list.actions'),
      cell: (a) => (
        <div className="row-actions">
          <Button
            variant="text"
            label={`${t(canWrite ? 'action.edit' : 'action.view')}: ${a.number} ${a.name}`}
            onClick={() => setView({ type: 'form', account: a })}
          >
            {t(canWrite ? 'action.edit' : 'action.view')}
          </Button>
          {canWrite && (
            <Button
              variant="text"
              label={`${t(a.active ? 'accounts.deactivate' : 'accounts.reactivate')}: ${a.number} ${a.name}`}
              disabled={toggle.isPending}
              onClick={() => toggle.mutate(a)}
            >
              {t(a.active ? 'accounts.deactivate' : 'accounts.reactivate')}
            </Button>
          )}
        </div>
      ),
    },
  ]

  const noFilter = search === '' && kind === '' && !includeInactive

  return (
    <>
      <h2>{t('accounts.title')}</h2>
      <p className="page-lead">
        {t('accounts.lead')} <HelpLink topic="why-accounts" label={t('accounts.title')} />
      </p>
      {importing && (
        <ImportChartCard
          onClose={() => setImporting(false)}
          onImported={(result) => {
            void queryClient.invalidateQueries({ queryKey: ACCOUNTS_KEY })
            setImporting(false)
            setNotice(
              t('accounts.import.done', {
                chart: t(`chart.${result.chart}`),
                added: result.added,
                skipped: result.skipped,
              }),
            )
          }}
        />
      )}
      {resetting && (
        <ResetChartCard
          onClose={() => setResetting(false)}
          onReset={(result) => {
            void queryClient.invalidateQueries({ queryKey: ACCOUNTS_KEY })
            setResetting(false)
            setNotice(t('accounts.reset.done', { deleted: result.deleted }))
          }}
        />
      )}
      <div className="list-tools">
        <TextField
          label={t('accounts.search')}
          type="search"
          name="search"
          value={searchInput}
          onChange={(e) => setSearchInput(e.target.value)}
        />
        <SelectField
          label={t('field.accountType')}
          name="type-filter"
          help="account-types"
          placeholder={t('accounts.allTypes')}
          options={ACCOUNT_KINDS.map((value) => ({ value, label: t(`accounts.type.${value}`) }))}
          value={kind}
          onChange={(value) => {
            setKind(value as AccountKind | '')
            setPage(1)
          }}
        />
        <FilterChip
          selected={includeInactive}
          onClick={() => {
            setIncludeInactive(!includeInactive)
            setPage(1)
          }}
        >
          {t('accounts.showInactive')}
        </FilterChip>
        {canWrite && (
          <>
            <Button onClick={() => setView({ type: 'form', account: null })}>
              {t('accounts.new')}
            </Button>
            <Button variant="tonal" onClick={() => setImporting(true)}>
              {t('accounts.import.open')}
            </Button>
            <Button variant="text" onClick={() => setResetting(true)}>
              {t('accounts.reset.open')}
            </Button>
          </>
        )}
      </div>
      {toggle.isError && <Banner tone="error">{describeAccountError(toggle.error, t)}</Banner>}
      {list.isPending ? (
        <EmptyState tone="loading" title={t('list.loading')} />
      ) : list.isError ? (
        <EmptyState tone="error" title={t('list.failedTitle')} text={t('list.failedText')}>
          <Button onClick={() => void list.refetch()}>{t('list.retry')}</Button>
        </EmptyState>
      ) : list.data.total === 0 && noFilter ? (
        <EmptyState
          icon="articles"
          title={t('accounts.empty')}
          text={t(canWrite ? 'accounts.emptyText' : 'accounts.emptyReadOnly')}
        />
      ) : (
        <>
          <div className="accounts-table">
            <DataTable
              caption={t('accounts.caption')}
              columns={columns}
              rows={list.data.items}
              rowKey={(a) => a.number}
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
