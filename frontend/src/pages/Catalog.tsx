import { useState } from 'react'
import { Banner, Button, Card, Chip, EmptyState, FilterChip } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { ErrorSummary } from '../ui/ErrorSummary.tsx'
import { DataTable, type Column } from '../ui/DataTable.tsx'
import { MoneyField } from '../ui/MoneyField.tsx'
import { StatusChip, type DocumentStatus } from '../ui/StatusChip.tsx'
import { TextField } from '../ui/TextField.tsx'

interface Row {
  number: string
  partner: string
  date: string
  amount: string
  status: DocumentStatus
}

const ROWS: Row[] = [
  {
    number: 'RE-2026-0010',
    partner: 'Muster GmbH',
    date: '2026-11-03',
    amount: '1234.50',
    status: 'paid',
  },
  {
    number: 'RE-2026-0009',
    partner: 'Beispiel AG',
    date: '2026-10-28',
    amount: '99.00',
    status: 'overdue',
  },
  {
    number: 'RE-2026-0011',
    partner: 'Muster GmbH',
    date: '2026-12-01',
    amount: '-250.00',
    status: 'draft',
  },
]

const STATUSES: DocumentStatus[] = [
  'draft',
  'released',
  'booked',
  'cancelled',
  'sent',
  'delivered',
  'paid',
  'overdue',
]

function columnsFor(
  formatDate: (v: string) => string,
  formatMoney: (v: string) => string,
): Column<Row>[] {
  return [
    {
      key: 'number',
      header: 'Nr.',
      cell: (r) => r.number,
      sortValue: (r) => r.number,
      csv: (r) => r.number,
    },
    {
      key: 'partner',
      header: 'Partner',
      cell: (r) => r.partner,
      sortValue: (r) => r.partner,
      csv: (r) => r.partner,
    },
    {
      key: 'date',
      header: 'Datum',
      cell: (r) => formatDate(r.date),
      sortValue: (r) => r.date,
      csv: (r) => r.date,
    },
    {
      key: 'amount',
      header: 'Betrag',
      numeric: true,
      cell: (r) => formatMoney(r.amount),
      sortValue: (r) => Number(r.amount),
      csv: (r) => r.amount,
    },
    { key: 'status', header: 'Status', cell: (r) => <StatusChip status={r.status} /> },
  ]
}

/** Development-only overview of all building blocks (route `/dev/catalog`, not part of the production bundle). */
export default function Catalog() {
  const { t, formatDate, formatMoney } = useI18n()
  const [filter, setFilter] = useState(false)
  const [amount, setAmount] = useState('1234.5')
  const [name, setName] = useState('')

  const columns = columnsFor(formatDate, formatMoney)

  return (
    <>
      <h1>{t('catalog.title')}</h1>
      <p className="page-lead">{t('catalog.intro')}</p>

      <Card heading={t('catalog.buttons')}>
        <div className="catalog-row">
          <Button>Filled</Button>
          <Button variant="tonal">Tonal</Button>
          <Button variant="text">Text</Button>
          <Button variant="danger">Danger</Button>
          <Button disabled>Disabled</Button>
        </div>
      </Card>

      <Card heading={t('catalog.chips')}>
        <div className="catalog-row">
          <Chip>Assist</Chip>
          <FilterChip selected={filter} onClick={() => setFilter(!filter)}>
            {t('table.filter')}
          </FilterChip>
          {STATUSES.map((status) => (
            <StatusChip key={status} status={status} />
          ))}
        </div>
      </Card>

      <Card heading={t('catalog.banners')}>
        <div className="catalog-column">
          <Banner tone="info">Info</Banner>
          <Banner tone="success">Success</Banner>
          <Banner tone="warning">Warning</Banner>
          <Banner tone="error" onDismiss={() => undefined} dismissLabel={t('banner.dismiss')}>
            Error
          </Banner>
        </div>
      </Card>

      <Card heading={t('catalog.empty')}>
        <EmptyState title={t('table.noRows')} />
      </Card>

      <Card heading={t('catalog.form')}>
        <div className="catalog-column">
          <ErrorSummary
            issues={[{ field: 'broken', label: t('form.field'), message: t('form.invalidAmount') }]}
          />
          <TextField
            label={t('form.field')}
            name="name"
            value={name}
            onChange={(e) => setName(e.target.value)}
            required
          />
          <TextField
            label={t('form.field')}
            name="broken"
            defaultValue="x"
            error={t('form.invalidAmount')}
          />
          <MoneyField label="Betrag" name="amount" value={amount} onChange={setAmount} />
        </div>
      </Card>

      <Card heading={t('catalog.table')}>
        <DataTable
          caption={t('catalog.table')}
          columns={columns}
          rows={ROWS}
          rowKey={(r) => r.number}
          csvName="belege"
          filterable
        />
      </Card>
    </>
  )
}
