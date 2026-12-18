import { RequirePermission, useAccess } from '../../auth/Access.tsx'
import { EmptyState } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { AccountsSection } from './AccountsSection.tsx'

/**
 * Accounting (E06): the chart of accounts (E06-01) for everybody with `bookings.read`; journal, reports and VAT
 * follow in the later issues of the epic and show up as an empty state until then.
 */
export function Accounting() {
  const { t } = useI18n()
  const { can } = useAccess()
  return (
    <RequirePermission permissions={['bookings.read', 'reports.read']}>
      <h1>{t('accounting.title')}</h1>
      {can('bookings.read') ? (
        <AccountsSection />
      ) : (
        <EmptyState
          icon="articles"
          title={t('accounting.empty')}
          text={t('accounting.emptyText')}
        />
      )}
    </RequirePermission>
  )
}
