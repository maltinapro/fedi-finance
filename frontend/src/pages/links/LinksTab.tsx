import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useMemo, useState } from 'react'
import { Link } from 'react-router'
import { useApi } from '../../api/ApiProvider.tsx'
import { ApiError } from '../../api/errors.ts'
import {
  LINK_STATES,
  LINKS_KEY,
  pendingCount,
  requestLink,
  useLinks,
  type PartnerLink,
  type PartnerLinkState,
} from '../../api/federation.ts'
import { listPartners, type Partner } from '../../api/masterdata.ts'
import { Banner, Button, Card, EmptyState, FilterChip, Snackbar } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { DataTable, type Column } from '../../ui/DataTable.tsx'
import { ErrorSummary } from '../../ui/ErrorSummary.tsx'
import { TextField } from '../../ui/TextField.tsx'
import { issuesOf, useSaveForm } from '../masterdata/formSupport.ts'
import { describeLinkError, LinkActions, LinkStateChip, useLinkDecision } from './linkSupport.tsx'

const PARTNERS_PER_PAGE = 100

/** The partners that were added by their domain, by that domain (best effort: the column stays empty on errors). */
function usePartnersByDomain() {
  const api = useApi()
  const query = useQuery({
    queryKey: ['partners', 'list', 'federated-links'],
    queryFn: ({ signal }) =>
      listPartners(api, { source: 'federated', per_page: PARTNERS_PER_PAGE }, signal),
  })
  return useMemo(() => {
    const byDomain = new Map<string, Partner>()
    for (const partner of query.data?.items ?? []) {
      if (partner.federation_domain) byDomain.set(partner.federation_domain, partner)
    }
    return byDomain
  }, [query.data])
}

function RequestForm() {
  const { t } = useI18n()
  const api = useApi()
  const queryClient = useQueryClient()
  const [domain, setDomain] = useState('')
  const [notice, setNotice] = useState<string | null>(null)

  const form = useSaveForm({
    validate: () => {
      const errors: Record<string, string> = {}
      if (domain.trim() === '') errors.domain = t('form.requiredError')
      return errors
    },
    build: () => domain.trim().toLowerCase(),
    save: (value: string) => requestLink(api, value),
    onSaved: (link) => {
      setDomain('')
      setNotice(t(`partners.federated.link.${link.state}`, { domain: link.domain }))
      void queryClient.invalidateQueries({ queryKey: LINKS_KEY })
    },
    describe: (error) => describeLinkError(error, t),
  })

  return (
    <form onSubmit={form.submit} noValidate>
      <Card heading={t('links.request.title')}>
        <p>{t('links.request.text')}</p>
        <ErrorSummary issues={issuesOf(form.errors, t)} />
        {form.failure && <Banner tone="error">{form.failure}</Banner>}
        <TextField
          label={t('partners.federated.domain')}
          hint={t('partners.federated.domainHint')}
          name="domain"
          value={domain}
          required
          autoComplete="off"
          inputMode="url"
          error={form.errors.domain}
          onChange={(event) => setDomain(event.target.value)}
        />
        <div className="form-actions">
          <Button type="submit" disabled={form.pending}>
            {t(form.pending ? 'links.request.sending' : 'links.request.submit')}
          </Button>
        </div>
      </Card>
      <Snackbar open={notice !== null} onClose={() => setNotice(null)}>
        {notice}
      </Snackbar>
    </form>
  )
}

/**
 * E05-14: the links to partner instances (E05-06) with their state: incoming requests are accepted or rejected, links
 * ended, own requests withdrawn and new ones sent. Needs `federation.manage`; the caller checks it.
 */
export function LinksTab({ onOpen }: { onOpen: (domain: string) => void }) {
  const { t, formatDateTime } = useI18n()
  const links = useLinks(true)
  const partners = usePartnersByDomain()
  const decision = useLinkDecision()
  const [filter, setFilter] = useState<PartnerLinkState | null>(null)

  const shown = useMemo(
    () => (links.data ?? []).filter((link) => filter === null || link.state === filter),
    [links.data, filter],
  )
  const pending = pendingCount(links.data)

  const columns: Column<PartnerLink>[] = [
    {
      key: 'domain',
      header: t('links.col.domain'),
      cell: (link) => link.domain,
      sortValue: (link) => link.domain,
    },
    {
      key: 'state',
      header: t('links.col.state'),
      cell: (link) => <LinkStateChip link={link} />,
      sortValue: (link) => t(`links.state.${link.state}`),
    },
    {
      key: 'partner',
      header: t('links.col.partner'),
      cell: (link) => {
        const partner = partners.get(link.domain)
        return partner ? (
          <Link to={`/partners?partner=${encodeURIComponent(partner.id)}`}>{partner.name}</Link>
        ) : (
          t('links.noPartner')
        )
      },
    },
    {
      key: 'updated',
      header: t('links.col.updated'),
      cell: (link) => formatDateTime(link.updated_at),
      sortValue: (link) => link.updated_at,
    },
    {
      key: 'actions',
      header: t('list.actions'),
      cell: (link) => (
        <LinkActions link={link} decision={decision} onOpen={(l) => onOpen(l.domain)} />
      ),
    },
  ]

  return (
    <>
      <p>{t('links.text')}</p>
      {pending > 0 && <Banner tone="warning">{t('links.pending', { count: pending })}</Banner>}
      {decision.failure && (
        <Banner tone="error" onDismiss={decision.clear} dismissLabel={t('banner.dismiss')}>
          {decision.failure}
        </Banner>
      )}
      {links.isPending ? (
        <EmptyState tone="loading" title={t('list.loading')} />
      ) : links.isError ? (
        links.error instanceof ApiError && links.error.status === 404 ? (
          <Banner tone="info">{t('links.disabled')}</Banner>
        ) : (
          <EmptyState tone="error" title={t('list.failedTitle')} text={t('list.failedText')}>
            <Button onClick={() => void links.refetch()}>{t('list.retry')}</Button>
          </EmptyState>
        )
      ) : (
        <>
          <fieldset className="list-tools" aria-label={t('links.filter')}>
            <FilterChip selected={filter === null} onClick={() => setFilter(null)}>
              {t('links.filter.all')} ({links.data.length})
            </FilterChip>
            {LINK_STATES.map((state) => (
              <FilterChip
                key={state}
                selected={filter === state}
                onClick={() => setFilter(filter === state ? null : state)}
              >
                {t(`links.state.${state}`)} (
                {links.data.filter((link) => link.state === state).length})
              </FilterChip>
            ))}
          </fieldset>
          {shown.length === 0 ? (
            <EmptyState
              title={t('links.empty')}
              text={t(filter === null ? 'links.emptyText' : 'links.emptyFiltered')}
            />
          ) : (
            <DataTable
              caption={t('links.caption')}
              columns={columns}
              rows={shown}
              rowKey={(link) => link.domain}
            />
          )}
        </>
      )}
      <RequestForm />
      <Snackbar open={decision.notice !== null} onClose={decision.clear}>
        {decision.notice}
      </Snackbar>
    </>
  )
}
