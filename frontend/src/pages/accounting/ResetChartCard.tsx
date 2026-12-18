import { useMutation, useQuery } from '@tanstack/react-query'
import { useApi } from '../../api/ApiProvider.tsx'
import { ACCOUNTS_KEY, listAccounts, resetChart, type ChartReset } from '../../api/accounts.ts'
import { Banner, Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { HelpLink } from '../../ui/HelpLink.tsx'
import { describeResetError } from './accountErrors.ts'

interface Props {
  onReset: (result: ChartReset) => void
  onClose: () => void
}

/**
 * Deletes the whole chart of accounts, e.g. to switch from SKR 04 to SKR 03 after a wrong import. The server refuses
 * (409) as soon as postings use the accounts; the card shows how many accounts would be deleted.
 */
export function ResetChartCard({ onReset, onClose }: Props) {
  const { t } = useI18n()
  const api = useApi()
  const count = useQuery({
    queryKey: [...ACCOUNTS_KEY, 'count'],
    queryFn: ({ signal }) => listAccounts(api, { include_inactive: true, per_page: 1 }, signal),
  })
  const mutation = useMutation({ mutationFn: () => resetChart(api), onSuccess: onReset })
  const total = count.data?.total

  return (
    <Card heading={t('accounts.reset.title')}>
      <p>
        {total === 0
          ? t('accounts.reset.empty')
          : t('accounts.reset.text', { count: total ?? '…' })}{' '}
        <HelpLink topic="accounts-reset" label={t('accounts.reset.title')} />
      </p>
      {mutation.isError && <Banner tone="error">{describeResetError(mutation.error, t)}</Banner>}
      <div className="form-actions">
        <Button
          variant="danger"
          disabled={mutation.isPending || !total}
          onClick={() => mutation.mutate()}
        >
          {t(mutation.isPending ? 'accounts.reset.running' : 'accounts.reset.run')}
        </Button>
        <Button variant="text" onClick={onClose}>
          {t('action.cancel')}
        </Button>
      </div>
    </Card>
  )
}
