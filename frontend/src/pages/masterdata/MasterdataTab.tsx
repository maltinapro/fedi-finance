import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { useAccess } from '../../auth/Access.tsx'
import type { ListQuery, VersionMeta } from '../../api/masterdata.ts'
import { Banner, Button, EmptyState, FilterChip, Snackbar } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { DataTable, type Column } from '../../ui/DataTable.tsx'
import { Pagination } from '../../ui/Pagination.tsx'
import { TextField } from '../../ui/TextField.tsx'
import { describeError } from './formSupport.ts'
import { VersionHistory } from './VersionHistory.tsx'

const PER_PAGE = 25
const SEARCH_DELAY_MS = 300

interface Page<Item> {
  items: Item[]
  total: number
}

export interface TabItem extends VersionMeta {
  id: string
  archived?: boolean
}

interface Props<Item extends TabItem> {
  /** Root of the query keys; mutations invalidate everything below it. */
  name: string
  /** Distinguishes tabs sharing a `name` (e.g. the partner kind); part of the query keys. */
  scope?: string
  caption: string
  searchLabel: string
  createLabel: string
  /** Extra buttons next to the create button of the list view. */
  toolbar?: ReactNode
  itemName: (item: Item) => string
  columns: readonly Column<Item>[]
  fetchPage: (query: ListQuery, signal: AbortSignal) => Promise<Page<Item>>
  fetchHistory: (id: string, signal: AbortSignal) => Promise<Item[]>
  setArchived: (item: Item, archived: boolean) => Promise<unknown>
  renderForm: (props: {
    item: Item | null
    readOnly: boolean
    onSaved: () => void
    onCancel: () => void
  }) => ReactNode
}

type View<Item> =
  { type: 'list' } | { type: 'form'; item: Item | null } | { type: 'history'; item: Item }

/**
 * One tab of the master data page: searchable, paginated table with create/edit form, archive/restore and the
 * version history. Writes are offered only with `masterdata.write`; everyone else gets read-only views.
 */
export function MasterdataTab<Item extends TabItem>({
  name,
  scope,
  caption,
  searchLabel,
  createLabel,
  toolbar,
  itemName,
  columns,
  fetchPage,
  fetchHistory,
  setArchived,
  renderForm,
}: Props<Item>) {
  const { t } = useI18n()
  const { can } = useAccess()
  const canWrite = can('masterdata.write')
  const queryClient = useQueryClient()
  const [view, setView] = useState<View<Item>>({ type: 'list' })
  const [searchInput, setSearchInput] = useState('')
  const [search, setSearch] = useState('')
  const [page, setPage] = useState(1)
  const [includeArchived, setIncludeArchived] = useState(false)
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
    () => ({ search, page, per_page: PER_PAGE, include_archived: includeArchived }),
    [search, page, includeArchived],
  )
  const list = useQuery({
    queryKey: [name, 'list', scope, params],
    queryFn: ({ signal }) => fetchPage(params, signal),
    placeholderData: keepPreviousData,
    enabled: view.type === 'list',
  })

  const archive = useMutation({
    mutationFn: ({ item, archived }: { item: Item; archived: boolean }) =>
      setArchived(item, archived),
    onSuccess: (_, { archived }) => {
      void queryClient.invalidateQueries({ queryKey: [name] })
      setNotice(t(archived ? 'form.archivedDone' : 'form.restoredDone'))
    },
  })

  const closeForm = (saved: boolean) => {
    if (saved) {
      void queryClient.invalidateQueries({ queryKey: [name] })
      setNotice(t('form.saved'))
    }
    setView({ type: 'list' })
  }

  if (view.type === 'form') {
    return renderForm({
      item: view.item,
      readOnly: !canWrite,
      onSaved: () => closeForm(true),
      onCancel: () => closeForm(false),
    })
  }

  if (view.type === 'history') {
    const { item } = view
    return (
      <>
        <h2>{t('history.title', { name: itemName(item) })}</h2>
        <VersionHistory
          queryKey={[name, 'history', item.id]}
          fetchHistory={(signal) => fetchHistory(item.id, signal)}
          caption={t('history.title', { name: itemName(item) })}
          summary={{
            header: t('history.name'),
            cell: (version) => itemName(version as unknown as Item),
          }}
        />
        <div className="form-actions">
          <Button variant="text" onClick={() => setView({ type: 'list' })}>
            {t('action.back')}
          </Button>
        </div>
      </>
    )
  }

  const actionColumn: Column<Item> = {
    key: 'actions',
    header: t('list.actions'),
    cell: (item) => {
      const label = itemName(item)
      return (
        <div className="row-actions">
          <Button
            variant="text"
            label={`${t(canWrite ? 'action.edit' : 'action.view')}: ${label}`}
            onClick={() => setView({ type: 'form', item })}
          >
            {t(canWrite ? 'action.edit' : 'action.view')}
          </Button>
          <Button
            variant="text"
            label={`${t('action.history')}: ${label}`}
            onClick={() => setView({ type: 'history', item })}
          >
            {t('action.history')}
          </Button>
          {canWrite && (
            <Button
              variant="text"
              label={`${t(item.archived ? 'action.restore' : 'action.archive')}: ${label}`}
              disabled={archive.isPending}
              onClick={() => archive.mutate({ item, archived: !item.archived })}
            >
              {t(item.archived ? 'action.restore' : 'action.archive')}
            </Button>
          )}
        </div>
      )
    },
  }

  return (
    <>
      <div className="list-tools">
        <TextField
          label={searchLabel}
          type="search"
          name="search"
          value={searchInput}
          onChange={(e) => setSearchInput(e.target.value)}
        />
        <FilterChip
          selected={includeArchived}
          onClick={() => {
            setIncludeArchived(!includeArchived)
            setPage(1)
          }}
        >
          {t('list.showArchived')}
        </FilterChip>
        {canWrite && (
          <Button onClick={() => setView({ type: 'form', item: null })}>{createLabel}</Button>
        )}
        {toolbar}
      </div>
      {archive.isError && <Banner tone="error">{describeError(archive.error, t)}</Banner>}
      {list.isPending ? (
        <EmptyState tone="loading" title={t('list.loading')} />
      ) : list.isError ? (
        <EmptyState tone="error" title={t('list.failedTitle')} text={t('list.failedText')}>
          <Button onClick={() => void list.refetch()}>{t('list.retry')}</Button>
        </EmptyState>
      ) : (
        <>
          <DataTable
            caption={caption}
            columns={[...columns, actionColumn]}
            rows={list.data.items}
            rowKey={(item) => item.id}
          />
          <Pagination page={page} perPage={PER_PAGE} total={list.data.total} onPage={setPage} />
        </>
      )}
      <Snackbar open={notice !== null} onClose={() => setNotice(null)}>
        {notice}
      </Snackbar>
    </>
  )
}
