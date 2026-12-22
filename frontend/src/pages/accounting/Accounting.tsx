import { useQuery } from '@tanstack/react-query'
import { useSearchParams } from 'react-router'
import { useApi } from '../../api/ApiProvider.tsx'
import { listRules, RULES_KEY } from '../../api/postings.ts'
import { RequirePermission, useAccess } from '../../auth/Access.tsx'
import { EmptyState } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { Tabs } from '../../ui/Tabs.tsx'
import { AccountsSection } from './AccountsSection.tsx'
import { JournalSection } from './JournalSection.tsx'
import { RulesSection } from './RulesSection.tsx'

const TAB_IDS = ['accounts', 'journal', 'rules'] as const
type TabId = (typeof TAB_IDS)[number]

/**
 * Accounting (E06): chart of accounts (E06-01), journal and posting rules (E06-02) for everybody with
 * `bookings.read`; the selected tab lives in `?tab=`. Reports and VAT follow in the later issues of the epic.
 */
export function Accounting() {
  const { t } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const [params, setParams] = useSearchParams()
  const requested = params.get('tab')
  const selected: TabId = TAB_IDS.find((id) => id === requested) ?? 'accounts'
  const canRead = can('bookings.read')
  const proposals = useQuery({
    queryKey: [...RULES_KEY, 'proposals'],
    queryFn: ({ signal }) => listRules(api, { status: 'proposed', per_page: 1 }, signal),
    enabled: canRead,
  })
  const open = proposals.data?.total ?? 0

  return (
    <RequirePermission permissions={['bookings.read', 'reports.read']}>
      <h1>{t('accounting.title')}</h1>
      {canRead ? (
        <Tabs
          label={t('accounting.tabs')}
          tabs={[
            { id: 'accounts', label: t('accounting.tab.accounts') },
            { id: 'journal', label: t('accounting.tab.journal') },
            {
              id: 'rules',
              label:
                open > 0
                  ? t('accounting.tab.rulesProposed', { count: open })
                  : t('accounting.tab.rules'),
            },
          ]}
          selected={selected}
          onSelect={(id) => setParams({ tab: id }, { replace: true })}
        >
          {selected === 'accounts' && <AccountsSection />}
          {selected === 'journal' && <JournalSection />}
          {selected === 'rules' && <RulesSection />}
        </Tabs>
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
