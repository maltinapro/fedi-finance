import { useSearchParams } from 'react-router'
import { RequirePermission } from '../auth/Access.tsx'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { Tabs } from '../ui/Tabs.tsx'
import { ArticlesTab } from './masterdata/ArticlesTab.tsx'
import { PartnerDetail } from './masterdata/PartnerDetail.tsx'
import { PartnersTab } from './masterdata/PartnersTab.tsx'

const TAB_IDS = ['customers', 'suppliers', 'federated', 'articles'] as const
type TabId = (typeof TAB_IDS)[number]

/** Master data: customers, suppliers, partners added by domain and articles (E04-12, E04-04). The selected tab lives in `?tab=`, a single partner in `?partner=`. */
export function Partners() {
  const { t } = useI18n()
  const [params, setParams] = useSearchParams()
  const requested = params.get('tab')
  const selected: TabId = TAB_IDS.find((id) => id === requested) ?? 'customers'

  const partnerId = params.get('partner')

  return (
    <RequirePermission permissions={['masterdata.read']}>
      <h1>{t('partners.title')}</h1>
      {partnerId ? (
        <PartnerDetail id={partnerId} onClose={() => setParams({}, { replace: true })} />
      ) : (
        <Tabs
          label={t('partners.tabs')}
          tabs={[
            { id: 'customers', label: t('partners.tab.customers') },
            { id: 'suppliers', label: t('partners.tab.suppliers') },
            { id: 'federated', label: t('partners.tab.federated') },
            { id: 'articles', label: t('partners.tab.articles') },
          ]}
          selected={selected}
          onSelect={(id) => setParams({ tab: id }, { replace: true })}
        >
          {selected === 'customers' && <PartnersTab key="customer" kind="customer" />}
          {selected === 'suppliers' && <PartnersTab key="supplier" kind="supplier" />}
          {selected === 'federated' && <PartnersTab key="federated" kind="federated" />}
          {selected === 'articles' && <ArticlesTab />}
        </Tabs>
      )}
    </RequirePermission>
  )
}
