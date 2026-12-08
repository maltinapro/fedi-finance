import type { ImportReport, RowReport } from '../../api/imports.ts'
import { Chip } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { MESSAGES, type MessageKey } from '../../i18n/messages.ts'
import { DataTable, type Column } from '../../ui/DataTable.tsx'
import { fieldLabel } from './formSupport.ts'

export function reportSummary(report: ImportReport) {
  return { created: report.created, duplicates: report.duplicates, errors: report.errors }
}

interface Props {
  report: ImportReport
  /** Caption of the row table. */
  caption: string
  /** Only list rows that are not simply created (duplicates and errors). */
  problemsOnly?: boolean
}

/** Counts of an import report and its rows with status, field errors and the reason of a duplicate. */
export function ImportReportView({ report, caption, problemsOnly = false }: Props) {
  const { t } = useI18n()
  const rows = problemsOnly ? report.rows.filter((row) => row.status !== 'created') : report.rows

  const columns: Column<RowReport>[] = [
    { key: 'line', header: t('import.col.line'), cell: (row) => row.line, numeric: true },
    { key: 'name', header: t('import.col.name'), cell: (row) => row.name ?? '–' },
    {
      key: 'status',
      header: t('import.col.status'),
      cell: (row) => <Chip kind="status">{t(`import.status.${row.status}`)}</Chip>,
    },
    {
      key: 'details',
      header: t('import.col.details'),
      cell: (row) => <RowDetails row={row} />,
    },
  ]

  return (
    <div className="import-report">
      <p>{t('import.counts', reportSummary(report))}</p>
      {report.ignored_columns.length > 0 && (
        <p className="field-hint">
          {t('import.ignoredColumns', { columns: report.ignored_columns.join(', ') })}
        </p>
      )}
      {rows.length > 0 && (
        <DataTable
          caption={caption}
          columns={columns}
          rows={rows}
          rowKey={(row) => String(row.line)}
        />
      )}
    </div>
  )
}

function RowDetails({ row }: { row: RowReport }) {
  const { t } = useI18n()
  const parts: string[] = []
  if (row.status === 'duplicate') {
    const key = `import.duplicate.${row.duplicate_reason}` as MessageKey
    if (row.duplicate_reason) parts.push(key in MESSAGES.de ? t(key) : row.duplicate_reason)
    if (row.duplicate_of_line != null)
      parts.push(t('import.sameAsLine', { line: row.duplicate_of_line }))
  }
  for (const error of row.errors) parts.push(`${fieldLabel(error.field, t)}: ${error.message}`)
  if (parts.length === 0) return <>–</>
  return (
    <ul className="plain-list">
      {parts.map((part) => (
        <li key={part}>{part}</li>
      ))}
    </ul>
  )
}
