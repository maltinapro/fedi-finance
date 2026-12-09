import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useApi } from '../../api/ApiProvider.tsx'
import { NOTIFICATIONS_KEY } from '../../api/notifications.ts'
import { checkVatId, vatCheckHistory, type VatCheckResult } from '../../api/vat.ts'
import { useAccess } from '../../auth/Access.tsx'
import { Banner, Button, Card, Chip } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { DataTable, type Column } from '../../ui/DataTable.tsx'
import { describeError } from './formSupport.ts'

interface Props {
  /** The number as typed in the form (it may differ from the stored one). */
  vatId: string
  /** The stored partner the result is linked to; `null` while the partner is new. */
  partnerId: string | null
}

const VIES_STATUSES = ['valid', 'invalid', 'unavailable']

/** E04-07: check a VAT ID (format, check digit, VIES) and list the past checks of the partner. */
export function VatCheck({ vatId, partnerId }: Props) {
  const { t, formatDateTime } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const queryClient = useQueryClient()
  const canCheck = can('masterdata.write')
  const history = useQuery({
    queryKey: ['vat-checks', partnerId],
    queryFn: ({ signal }) => vatCheckHistory(api, partnerId!, signal),
    enabled: partnerId !== null,
  })
  const check = useMutation({
    mutationFn: () => checkVatId(api, vatId, partnerId ?? undefined),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ['vat-checks'] })
      void queryClient.invalidateQueries({ queryKey: NOTIFICATIONS_KEY })
    },
  })
  const missingId = vatId.trim() === ''

  const viesText = (result: VatCheckResult) =>
    result.vies_status && VIES_STATUSES.includes(result.vies_status)
      ? t(`vat.vies.${result.vies_status as 'valid' | 'invalid' | 'unavailable'}`)
      : t('vat.vies.none')

  const columns: Column<VatCheckResult>[] = [
    {
      key: 'date',
      header: t('vat.col.date'),
      cell: (r) => formatDateTime(r.checked_at),
      sortValue: (r) => r.checked_at,
    },
    { key: 'vatId', header: t('vat.col.vatId'), cell: (r) => r.vat_id },
    {
      key: 'outcome',
      header: t('vat.col.outcome'),
      cell: (r) => <Chip kind="status">{t(`vat.outcome.${r.outcome}`)}</Chip>,
    },
    { key: 'by', header: t('vat.col.by'), cell: (r) => r.checked_by },
  ]

  return (
    <Card heading={t('vat.title')}>
      {canCheck && (
        <div className="form-actions">
          <Button
            variant="tonal"
            disabled={missingId || check.isPending}
            onClick={() => check.mutate()}
          >
            {t(check.isPending ? 'vat.checking' : 'vat.check')}
          </Button>
          {missingId && <p className="field-hint">{t('vat.needId')}</p>}
          {partnerId === null && !missingId && <p className="field-hint">{t('vat.unlinked')}</p>}
        </div>
      )}
      {check.isError && <Banner tone="error">{describeError(check.error, t)}</Banner>}
      {check.data && (
        <div className="vat-result" aria-live="polite">
          <p>
            <Chip kind="status">{t(`vat.outcome.${check.data.outcome}`)}</Chip>{' '}
            <strong>{check.data.vat_id}</strong>
          </p>
          <dl>
            <dt>{t('vat.format')}</dt>
            <dd>{t(check.data.format_valid ? 'vat.formatOk' : 'vat.formatBad')}</dd>
            <dt>{t('vat.checksum')}</dt>
            <dd>
              {check.data.checksum_valid == null
                ? t('vat.checksumNone')
                : t(check.data.checksum_valid ? 'vat.checksumOk' : 'vat.checksumBad')}
            </dd>
            <dt>{t('vat.vies')}</dt>
            <dd>{viesText(check.data)}</dd>
          </dl>
          <p className="field-hint">
            {t('vat.checkedAt', {
              at: formatDateTime(check.data.checked_at),
              by: check.data.checked_by,
            })}
          </p>
        </div>
      )}
      {partnerId !== null && (
        <div className="vat-history">
          <h3>{t('vat.history')}</h3>
          {history.isPending ? (
            <p>{t('list.loading')}</p>
          ) : history.isError ? (
            <p className="field-error">{t('vat.historyFailed')}</p>
          ) : history.data.length === 0 ? (
            <p>{t('vat.historyEmpty')}</p>
          ) : (
            <DataTable
              caption={t('vat.history')}
              columns={columns}
              rows={history.data}
              rowKey={(r) => r.id}
            />
          )}
        </div>
      )}
    </Card>
  )
}
