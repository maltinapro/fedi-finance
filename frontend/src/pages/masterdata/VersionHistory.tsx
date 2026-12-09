import { useQuery } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import type { VersionMeta } from '../../api/masterdata.ts'
import { Banner, EmptyState } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { DataTable, type Column } from '../../ui/DataTable.tsx'

interface Props<Version extends VersionMeta> {
  /** TanStack Query key of the history request. */
  queryKey: readonly unknown[]
  fetchHistory: (signal: AbortSignal) => Promise<Version[]>
  caption: string
  /** Optional extra column (e.g. the name of the version), shown after the version number. */
  summary?: { header: string; cell: (version: Version) => ReactNode }
}

/** Versions of a master data entity (GET .../history), newest first, with validity period and author. */
export function VersionHistory<Version extends VersionMeta>({
  queryKey,
  fetchHistory,
  caption,
  summary,
}: Props<Version>) {
  const { t, formatDateTime } = useI18n()
  const query = useQuery({ queryKey, queryFn: ({ signal }) => fetchHistory(signal) })

  if (query.isPending) return <EmptyState tone="loading" title={t('list.loading')} />
  if (query.isError) return <Banner tone="error">{t('history.failed')}</Banner>

  const columns: Column<Version>[] = [
    {
      key: 'version',
      header: t('history.version'),
      cell: (v) => (
        <>
          {v.version}
          {v.valid_to == null && <span className="history-current"> ({t('history.current')})</span>}
        </>
      ),
    },
    ...(summary ? [{ key: 'summary', header: summary.header, cell: summary.cell }] : []),
    {
      key: 'valid_from',
      header: t('history.validFrom'),
      cell: (v) => formatDateTime(v.valid_from),
    },
    {
      key: 'valid_to',
      header: t('history.validTo'),
      cell: (v) => (v.valid_to ? formatDateTime(v.valid_to) : '–'),
    },
    { key: 'changed_by', header: t('history.changedBy'), cell: (v) => v.changed_by },
  ]
  const versions = [...query.data].sort((a, b) => b.version - a.version)
  return (
    <DataTable
      caption={caption}
      columns={columns}
      rows={versions}
      rowKey={(v) => String(v.version)}
    />
  )
}
