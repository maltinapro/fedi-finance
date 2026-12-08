import { useMemo, useState, type ReactNode } from 'react'
import { Button } from '../design'
import { TextField } from './TextField.tsx'
import { ShellIcon } from '../components/icons.tsx'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { downloadCsv } from '../lib/csv.ts'

export interface Column<Row> {
  key: string
  header: string
  cell: (row: Row) => ReactNode
  /** Makes the column sortable; numbers and strings sort naturally (`localeCompare` with numeric collation). */
  sortValue?: (row: Row) => string | number
  /** Amounts and other numbers: right-aligned, tabular figures. */
  numeric?: boolean
  /** Plain text of the cell for the CSV export; the column is left out of the export without it. */
  csv?: (row: Row) => string
}

interface Props<Row> {
  caption: string
  columns: readonly Column<Row>[]
  rows: readonly Row[]
  rowKey: (row: Row) => string
  /** Shows the export button; the file name without extension. */
  csvName?: string
  /** Shows a search field; a row matches if any column with `csv` or `sortValue` contains the text. */
  filterable?: boolean
}

type Direction = 'ascending' | 'descending'

export function sortRows<Row>(
  rows: readonly Row[],
  column: Column<Row> | undefined,
  direction: Direction,
  locale: string,
): Row[] {
  const value = column?.sortValue
  if (!value) return [...rows]
  const factor = direction === 'ascending' ? 1 : -1
  return [...rows].sort((a, b) => {
    const x = value(a)
    const y = value(b)
    const order =
      typeof x === 'number' && typeof y === 'number'
        ? x - y
        : String(x).localeCompare(String(y), locale, { numeric: true })
    return order * factor
  })
}

/**
 * Sortable table with tabular figures and right-aligned numbers. Below 840 px every row becomes a card (label and
 * value per line); the markup stays a real table for assistive technology.
 */
export function filterRows<Row>(
  rows: readonly Row[],
  columns: readonly Column<Row>[],
  query: string,
  locale: string,
): Row[] {
  const needle = query.trim().toLocaleLowerCase(locale)
  if (!needle) return [...rows]
  return rows.filter((row) =>
    columns.some((c) => {
      const value = c.csv?.(row) ?? c.sortValue?.(row)
      return value !== undefined && String(value).toLocaleLowerCase(locale).includes(needle)
    }),
  )
}

export function DataTable<Row>({
  caption,
  columns,
  rows,
  rowKey,
  csvName,
  filterable,
}: Props<Row>) {
  const { t, locale } = useI18n()
  const [sort, setSort] = useState<{ key: string; direction: Direction } | null>(null)
  const column = columns.find((c) => c.key === sort?.key)
  const [query, setQuery] = useState('')
  const sorted = useMemo(
    () =>
      sortRows(
        filterRows(rows, columns, query, locale),
        column,
        sort?.direction ?? 'ascending',
        locale,
      ),
    [rows, columns, query, column, sort?.direction, locale],
  )

  const toggle = (key: string) =>
    setSort((current) =>
      current?.key === key
        ? { key, direction: current.direction === 'ascending' ? 'descending' : 'ascending' }
        : { key, direction: 'ascending' },
    )

  const exportCsv = () => {
    const exported = columns.filter((c) => c.csv)
    downloadCsv(`${csvName}.csv`, [
      exported.map((c) => c.header),
      ...sorted.map((row) => exported.map((c) => c.csv!(row))),
    ])
  }

  return (
    <div className="data-table">
      {(filterable || csvName) && (
        <div className="data-table-tools">
          {filterable && (
            <TextField
              label={t('table.search')}
              type="search"
              name="table-search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          )}
          {csvName && (
            <Button variant="tonal" onClick={exportCsv} disabled={sorted.length === 0}>
              {t('table.exportCsv')}
            </Button>
          )}
        </div>
      )}
      <table>
        <caption className="sr-only">{caption}</caption>
        <thead>
          <tr>
            {columns.map((c) => (
              <th
                key={c.key}
                scope="col"
                className={c.numeric ? 'numeric' : undefined}
                aria-sort={sort?.key === c.key ? sort.direction : c.sortValue ? 'none' : undefined}
              >
                {c.sortValue ? (
                  <button
                    type="button"
                    onClick={() => toggle(c.key)}
                    title={t('table.sortBy', { column: c.header })}
                  >
                    {c.header}
                    {sort?.key === c.key && (
                      <ShellIcon
                        name={sort.direction === 'ascending' ? 'sortUp' : 'sortDown'}
                        size={18}
                      />
                    )}
                  </button>
                ) : (
                  c.header
                )}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {sorted.map((row) => (
            <tr key={rowKey(row)}>
              {columns.map((c) => (
                <td key={c.key} data-label={c.header} className={c.numeric ? 'numeric' : undefined}>
                  {c.cell(row)}
                </td>
              ))}
            </tr>
          ))}
          {sorted.length === 0 && (
            <tr>
              <td colSpan={columns.length} className="data-table-empty">
                {t('table.noRows')}
              </td>
            </tr>
          )}
        </tbody>
      </table>
    </div>
  )
}
