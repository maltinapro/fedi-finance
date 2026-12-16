import { useSearchParams } from 'react-router'
import { pendingCount, useLinks } from '../api/federation.ts'
import { RequirePermission, useAccess } from '../auth/Access.tsx'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { Tabs } from '../ui/Tabs.tsx'
import { LinkDetail } from './links/LinkDetail.tsx'
import { LinksTab } from './links/LinksTab.tsx'
import { ArticlesTab } from './masterdata/ArticlesTab.tsx'
import { PartnerDetail } from './masterdata/PartnerDetail.tsx'
import { PartnersTab } from './masterdata/PartnersTab.tsx'

const TAB_IDS = ['customers', 'suppliers', 'federated', 'links', 'articles'] as const
type TabId = (typeof TAB_IDS)[number]

/**
 * Master data: customers, suppliers, partners added by domain, the links to partner instances (E05-14, only with
 * `federation.manage`) and articles (E04-12, E04-04). The selected tab lives in `?tab=`, a single partner in
 * `?partner=`, a single link in `?tab=links&link=<domain>`.
 */
export function Partners() {
  const { t } = useI18n()
  const [params, setParams] = useSearchParams()
  const { can } = useAccess()
  const canLink = can('federation.manage')
  const links = useLinks(canLink)
  const pending = pendingCount(links.data)
  const requested = params.get('tab')
  const selected: TabId =
    TAB_IDS.find((id) => id === requested && (id !== 'links' || canLink)) ?? 'customers'

  const partnerId = params.get('partner')
  const linkDomain = selected === 'links' ? params.get('link') : null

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
            ...(canLink
              ? [
                  {
                    id: 'links' as const,
                    label:
                      pending > 0
                        ? t('partners.tab.linksPending', { count: pending })
                        : t('partners.tab.links'),
                  },
                ]
              : []),
            { id: 'articles', label: t('partners.tab.articles') },
          ]}
          selected={selected}
          onSelect={(id) => setParams({ tab: id }, { replace: true })}
        >
          {selected === 'customers' && <PartnersTab key="customer" kind="customer" />}
          {selected === 'suppliers' && <PartnersTab key="supplier" kind="supplier" />}
          {selected === 'federated' && <PartnersTab key="federated" kind="federated" />}
          {selected === 'links' &&
            (linkDomain ? (
              <LinkDetail
                domain={linkDomain}
                onClose={() => setParams({ tab: 'links' }, { replace: true })}
              />
            ) : (
              <LinksTab onOpen={(domain) => setParams({ tab: 'links', link: domain })} />
            ))}
          {selected === 'articles' && <ArticlesTab />}
        </Tabs>
      )}
    </RequirePermission>
  )
}
