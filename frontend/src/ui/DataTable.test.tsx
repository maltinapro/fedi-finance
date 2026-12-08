// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { I18nProvider } from '../i18n/I18nProvider.tsx'
import { DataTable, sortRows, type Column } from './DataTable.tsx'

interface Row {
  id: string
  name: string
  amount: number
}

const ROWS: Row[] = [
  { id: '1', name: 'Beta 10', amount: 5 },
  { id: '2', name: 'Alpha', amount: 20 },
  { id: '3', name: 'Beta 2', amount: -1 },
]

const COLUMNS: Column<Row>[] = [
  { key: 'name', header: 'Name', cell: (r) => r.name, sortValue: (r) => r.name },
  {
    key: 'amount',
    header: 'Amount',
    cell: (r) => r.amount,
    sortValue: (r) => r.amount,
    numeric: true,
  },
  { key: 'note', header: 'Note', cell: () => '–' },
]

afterEach(cleanup)

const names = () =>
  screen
    .getAllByRole('row')
    .slice(1)
    .map((row) => within(row).getAllByRole('cell')[0]?.textContent)

describe('sortRows', () => {
  it('sorts numbers numerically and strings naturally', () => {
    const [name, amount] = COLUMNS
    expect(sortRows(ROWS, name, 'ascending', 'en').map((r) => r.name)).toEqual([
      'Alpha',
      'Beta 2',
      'Beta 10',
    ])
    expect(sortRows(ROWS, amount, 'descending', 'en').map((r) => r.amount)).toEqual([20, 5, -1])
  })

  it('keeps the order without a sortable column', () => {
    expect(sortRows(ROWS, COLUMNS[2], 'ascending', 'en')).toEqual(ROWS)
  })
})

describe('DataTable', () => {
  const renderTable = (rows = ROWS) =>
    render(
      <I18nProvider initial="en">
        <DataTable caption="Rows" columns={COLUMNS} rows={rows} rowKey={(r) => r.id} />
      </I18nProvider>,
    )

  it('sorts by a clicked header and exposes aria-sort', () => {
    renderTable()
    const header = screen.getByRole('columnheader', { name: 'Name' })
    expect(header.getAttribute('aria-sort')).toBe('none')
    fireEvent.click(within(header).getByRole('button'))
    expect(names()).toEqual(['Alpha', 'Beta 2', 'Beta 10'])
    expect(header.getAttribute('aria-sort')).toBe('ascending')
    fireEvent.click(within(header).getByRole('button'))
    expect(names()).toEqual(['Beta 10', 'Beta 2', 'Alpha'])
    expect(header.getAttribute('aria-sort')).toBe('descending')
  })

  it('does not offer sorting for columns without sort value', () => {
    renderTable()
    const header = screen.getByRole('columnheader', { name: 'Note' })
    expect(header.getAttribute('aria-sort')).toBeNull()
    expect(within(header).queryByRole('button')).toBeNull()
  })

  it('right-aligns numeric cells', () => {
    renderTable()
    expect(screen.getByRole('columnheader', { name: 'Amount' }).className).toBe('numeric')
  })

  it('says so when there are no rows', () => {
    renderTable([])
    expect(screen.getByText('No entries')).toBeTruthy()
  })
})
