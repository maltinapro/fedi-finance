import { useQuery } from '@tanstack/react-query'
import { useApi } from './ApiProvider.tsx'
import type { ApiClient } from './client.ts'
import { unwrap } from './errors.ts'
import type { components } from './schema.d.ts'

type Schemas = components['schemas']

export type PartnerLink = Schemas['PartnerLink']
export type PartnerLinkState = Schemas['PartnerLinkState']
export type PartnerCompany = Schemas['PartnerCompany']

/** Every state a link can be in, in the order the filter offers them. */
export const LINK_STATES: readonly PartnerLinkState[] = [
  'received',
  'requested',
  'linked',
  'rejected',
  'removed',
]

export const LINKS_KEY = ['federation', 'links'] as const

/** All links to partner instances, the most recently changed first (E05-06). */
export async function listLinks(client: ApiClient, signal?: AbortSignal) {
  return unwrap(await client.GET('/api/v1/federation/links', { signal })).items
}

/** Asks the instance behind `domain` to link up; it stays `requested` until the partner answers. */
export async function requestLink(client: ApiClient, domain: string) {
  return unwrap(await client.POST('/api/v1/federation/links', { body: { domain } }))
}

export type LinkDecision = 'accept' | 'reject' | 'remove'

/** Accepts or rejects a request of a partner, ends a link or withdraws an own request (`remove`). */
export async function decideLink(client: ApiClient, domain: string, decision: LinkDecision) {
  const params = { path: { domain } }
  switch (decision) {
    case 'accept':
      return unwrap(await client.POST('/api/v1/federation/links/{domain}/accept', { params }))
    case 'reject':
      return unwrap(await client.POST('/api/v1/federation/links/{domain}/reject', { params }))
    case 'remove':
      return unwrap(await client.POST('/api/v1/federation/links/{domain}/remove', { params }))
  }
}

/** The master data a linked partner released to this instance (E05-07). */
export async function partnerCompany(client: ApiClient, domain: string, signal?: AbortSignal) {
  return unwrap(
    await client.GET('/api/v1/federation/links/{domain}/company', {
      params: { path: { domain } },
      signal,
    }),
  )
}

/** Fetches the partner's data by hand and delivers the own company to it. */
export async function syncPartner(client: ApiClient, domain: string) {
  return unwrap(
    await client.POST('/api/v1/federation/links/{domain}/sync', { params: { path: { domain } } }),
  )
}

/** The links, loaded once; `enabled` is off for identities without `federation.manage`. */
export function useLinks(enabled: boolean) {
  const api = useApi()
  return useQuery({
    queryKey: LINKS_KEY,
    queryFn: ({ signal }) => listLinks(api, signal),
    enabled,
  })
}

/** Number of requests of partners that wait for a decision. */
export function pendingCount(links: readonly PartnerLink[] | undefined): number {
  return links?.filter((link) => link.state === 'received').length ?? 0
}
