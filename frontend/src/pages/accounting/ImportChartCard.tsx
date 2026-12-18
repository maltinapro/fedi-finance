import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import { importChart, type ChartImported, type ChartOfAccounts } from '../../api/accounts.ts'
import { ApiError } from '../../api/errors.ts'
import { Banner, Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { HelpLink } from '../../ui/HelpLink.tsx'
import { SelectField } from '../../ui/SelectField.tsx'
import { CHARTS_OF_ACCOUNTS } from '../masterdata/companyDraft.ts'
import { describeImportError } from './accountErrors.ts'

interface Props {
  onImported: (result: ChartImported) => void
  onClose: () => void
}

/**
 * Import of a standard chart (SKR 03/04). Without a choice the server uses the chart of the company's tax profile;
 * a second chart cannot be mixed in (409).
 */
export function ImportChartCard({ onImported, onClose }: Props) {
  const { t } = useI18n()
  const api = useApi()
  const [chart, setChart] = useState<ChartOfAccounts | ''>('')
  const mutation = useMutation({
    mutationFn: () => importChart(api, chart === '' ? null : chart),
    onSuccess: onImported,
  })
  const fieldError =
    mutation.error instanceof ApiError && mutation.error.fieldErrors().chart
      ? t('accounts.import.chartRequired')
      : undefined

  return (
    <Card heading={t('accounts.import.title')}>
      <p>
        {t('accounts.import.text')}{' '}
        <HelpLink topic="accounts-import" label={t('accounts.import.title')} />
      </p>
      {mutation.isError && !fieldError && (
        <Banner tone="error">{describeImportError(mutation.error, t)}</Banner>
      )}
      <SelectField
        label={t('field.chartOfAccounts')}
        name="chart"
        help="account-chart"
        placeholder={t('accounts.import.fromCompany')}
        options={CHARTS_OF_ACCOUNTS.map((value) => ({ value, label: t(`chart.${value}`) }))}
        value={chart}
        error={fieldError}
        onChange={(value) => setChart(value as ChartOfAccounts | '')}
      />
      <div className="form-actions">
        <Button disabled={mutation.isPending} onClick={() => mutation.mutate()}>
          {t(mutation.isPending ? 'accounts.import.running' : 'accounts.import.run')}
        </Button>
        <Button variant="text" onClick={onClose}>
          {t('action.cancel')}
        </Button>
      </div>
    </Card>
  )
}
