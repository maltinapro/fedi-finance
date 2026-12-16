import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { useApi } from '../../api/ApiProvider.tsx'
import { ApiError } from '../../api/errors.ts'
import {
  partnerCompany,
  syncPartner,
  useLinks,
  type PartnerCompany,
  type PartnerLink,
} from '../../api/federation.ts'
import { listPartners } from '../../api/masterdata.ts'
import { Banner, Button, Card, Snackbar } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { MESSAGES, type MessageKey } from '../../i18n/messages.ts'
import { describeLinkError, LinkActions, LinkStateChip, useLinkDecision } from './linkSupport.tsx'

function Facts({ rows }: { rows: [string, ReactNode][] }) {
  return (
    <dl className="link-facts">
      {rows
        .filter(([, value]) => value !== null && value !== undefined && value !== '')
        .map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
    </dl>
  )
}

/** The master data a linked partner released (E05-07), with the manual comparison. */
function PartnerData({ domain }: { domain: string }) {
  const { t, formatDateTime } = useI18n()
  const api = useApi()
  const queryClient = useQueryClient()
  const key = ['federation', 'company', domain]
  const query = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => partnerCompany(api, domain, signal),
    retry: false,
  })
  const sync = useMutation({
    mutationFn: () => syncPartner(api, domain),
    onSuccess: (company) => queryClient.setQueryData(key, company),
  })

  const missing = query.error instanceof ApiError && query.error.status === 404
  const company: PartnerCompany | undefined = sync.data ?? query.data
  const legalFormKey = company ? (`legalForm.${company.legal_form}` as MessageKey) : null

  return (
    <Card heading={t('links.company.title', { domain })}>
      <p>{t('links.company.text')}</p>
      {query.isPending ? (
        <p>{t('list.loading')}</p>
      ) : company ? (
        <Facts
          rows={[
            [t('field.name'), company.name],
            [
              t('field.legalForm'),
              legalFormKey && legalFormKey in MESSAGES.de ? t(legalFormKey) : company.legal_form,
            ],
            [
              t('field.address'),
              company.address &&
                [
                  company.address.street,
                  [company.address.postal_code, company.address.city].filter(Boolean).join(' '),
                  company.address.country,
                ]
                  .filter(Boolean)
                  .join(', '),
            ],
            [t('field.email'), company.email],
            [t('field.phone'), company.phone],
            [t('field.website'), company.website],
            [t('field.vatId'), company.vat_id],
            [t('field.taxNumber'), company.tax_number],
            [t('field.registerCourt'), company.register_court],
            [t('field.registerNumber'), company.register_number],
            [t('field.managingDirectors'), company.managing_directors.join(', ')],
            [
              t('field.bankAccounts'),
              company.bank_accounts.length > 0 && (
                <ul className="plain-list">
                  {company.bank_accounts.map((account) => (
                    <li key={account.iban}>
                      {[account.iban, account.bic, account.bank_name].filter(Boolean).join(' · ')}
                    </li>
                  ))}
                </ul>
              ),
            ],
            [t('links.company.version'), String(company.version)],
            [t('links.company.updated'), company.updated ? formatDateTime(company.updated) : null],
            [t('links.company.received'), formatDateTime(company.received_at)],
          ]}
        />
      ) : missing ? (
        <Banner tone="info">{t('links.company.none')}</Banner>
      ) : (
        <Banner tone="error">{t('links.company.failed')}</Banner>
      )}
      {sync.isError && <Banner tone="error">{describeLinkError(sync.error, t)}</Banner>}
      <div className="form-actions">
        <Button variant="tonal" disabled={sync.isPending} onClick={() => sync.mutate()}>
          {t(sync.isPending ? 'links.company.syncing' : 'links.company.sync')}
        </Button>
      </div>
      <Snackbar open={sync.isSuccess} onClose={() => sync.reset()}>
        {t('links.company.synced', { domain })}
      </Snackbar>
    </Card>
  )
}

function Overview({ link }: { link: PartnerLink }) {
  const { t, formatDateTime } = useI18n()
  const api = useApi()
  const decision = useLinkDecision()
  const partners = useQuery({
    queryKey: ['partners', 'list', 'federated-links'],
    queryFn: ({ signal }) => listPartners(api, { source: 'federated', per_page: 100 }, signal),
  })
  const partner = partners.data?.items.find((p) => p.federation_domain === link.domain)

  return (
    <>
      <Card heading={link.domain}>
        <p aria-live="polite">
          {t(`partners.federated.link.${link.state}`, { domain: link.domain })}
        </p>
        {decision.failure && (
          <Banner tone="error" onDismiss={decision.clear} dismissLabel={t('banner.dismiss')}>
            {decision.failure}
          </Banner>
        )}
        <Facts
          rows={[
            [t('links.detail.state'), <LinkStateChip key="state" link={link} />],
            [t('links.detail.actor'), link.actor_url],
            [t('links.detail.created'), formatDateTime(link.created_at)],
            [t('links.detail.updated'), formatDateTime(link.updated_at)],
            [
              t('links.detail.partner'),
              partner && (
                <Link to={`/partners?partner=${encodeURIComponent(partner.id)}`}>
                  {partner.name}
                </Link>
              ),
            ],
          ]}
        />
        <LinkActions link={link} decision={decision} />
      </Card>
      <Snackbar open={decision.notice !== null} onClose={decision.clear}>
        {decision.notice}
      </Snackbar>
      {link.state === 'linked' && <PartnerData domain={link.domain} />}
    </>
  )
}

/** One link opened by domain (`/partners?tab=links&link=<domain>`, e.g. from a notification). */
export function LinkDetail({ domain, onClose }: { domain: string; onClose: () => void }) {
  const { t } = useI18n()
  const links = useLinks(true)
  const link = links.data?.find((item) => item.domain === domain)

  return (
    <>
      {links.isPending ? (
        <p>{t('list.loading')}</p>
      ) : links.isError ? (
        <Banner tone="error">{t('list.failedText')}</Banner>
      ) : link ? (
        <Overview link={link} />
      ) : (
        <Banner tone="warning">{t('links.detail.notFound', { domain })}</Banner>
      )}
      <div className="form-actions">
        <Button variant="text" onClick={onClose}>
          {t('action.back')}
        </Button>
      </div>
    </>
  )
}
