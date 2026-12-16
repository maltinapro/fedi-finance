import { useQuery } from '@tanstack/react-query'
import { useApi } from './ApiProvider.tsx'
import type { ApiClient } from './client.ts'
import { ApiError, unwrap } from './errors.ts'
import type { components } from './schema.d.ts'

type Schemas = components['schemas']

export type Partner = Schemas['Partner']
export type PartnerData = Schemas['PartnerData']
export type PartnerPage = Schemas['PartnerPage']
export type PartnerSource = Schemas['PartnerSource']
export type FederatedPartner = Schemas['FederatedPartner']
export type AddFederatedPartner = Schemas['AddFederatedPartner']
export type Article = Schemas['Article']
export type ArticleData = Schemas['ArticleData']
export type ArticlePage = Schemas['ArticlePage']
export type Company = Schemas['Company']
export type CompanyData = Schemas['CompanyData']
export type Contact = Schemas['Contact']
export type BankAccount = Schemas['BankAccount']
export type EInvoiceProfile = Schemas['EInvoiceProfile']
export type LegalForm = Schemas['LegalForm']
export type VersionMeta = Schemas['VersionMeta']
export type Tenant = Schemas['Tenant']
export type TaxProfile = Schemas['TaxProfile']
export type TaxMode = Schemas['TaxMode']
export type ChartOfAccounts = Schemas['ChartOfAccounts']
export type VatPeriod = Schemas['VatPeriod']
export type FieldVisibility = Schemas['FieldVisibility']
export type Visibility = Schemas['Visibility']
export type Features = Schemas['Features']

export interface ListQuery {
  search?: string
  page?: number
  per_page?: number
  include_archived?: boolean
}

export interface PartnerQuery extends ListQuery {
  kind?: 'customer' | 'supplier'
  /** Only partners that were added by their domain (`federated`). */
  source?: 'federated'
}

const nonEmpty = (query: ListQuery) => ({ ...query, search: query.search?.trim() || undefined })

export async function listPartners(client: ApiClient, query: PartnerQuery, signal?: AbortSignal) {
  return unwrap(
    await client.GET('/api/v1/partners', { params: { query: nonEmpty(query) }, signal }),
  )
}

export async function savePartner(client: ApiClient, id: string | null, body: PartnerData) {
  return id === null
    ? unwrap(await client.POST('/api/v1/partners', { body }))
    : unwrap(await client.PUT('/api/v1/partners/{id}', { params: { path: { id } }, body }))
}

/** E04-04: adds a partner by the domain of its FediFinance instance (discovery, link request, import of its data). */
export async function addFederatedPartner(client: ApiClient, body: AddFederatedPartner) {
  return unwrap(await client.POST('/api/v1/partners/federated', { body }))
}

export async function getPartner(client: ApiClient, id: string, signal?: AbortSignal) {
  return unwrap(await client.GET('/api/v1/partners/{id}', { params: { path: { id } }, signal }))
}

export async function partnerHistory(client: ApiClient, id: string, signal?: AbortSignal) {
  return unwrap(
    await client.GET('/api/v1/partners/{id}/history', { params: { path: { id } }, signal }),
  )
}

export async function listArticles(client: ApiClient, query: ListQuery, signal?: AbortSignal) {
  return unwrap(
    await client.GET('/api/v1/articles', { params: { query: nonEmpty(query) }, signal }),
  )
}

export async function saveArticle(client: ApiClient, id: string | null, body: ArticleData) {
  return id === null
    ? unwrap(await client.POST('/api/v1/articles', { body }))
    : unwrap(await client.PUT('/api/v1/articles/{id}', { params: { path: { id } }, body }))
}

export async function articleHistory(client: ApiClient, id: string, signal?: AbortSignal) {
  return unwrap(
    await client.GET('/api/v1/articles/{id}/history', { params: { path: { id } }, signal }),
  )
}

/** The current company, or `null` while it is not configured (the API answers 404 then). */
export async function fetchCompany(client: ApiClient, signal?: AbortSignal) {
  try {
    return unwrap(await client.GET('/api/v1/company', { signal }))
  } catch (error) {
    if (error instanceof ApiError && error.status === 404) return null
    throw error
  }
}

export async function saveCompany(client: ApiClient, body: CompanyData) {
  return unwrap(await client.PUT('/api/v1/company', { body }))
}

export async function companyHistory(client: ApiClient, signal?: AbortSignal) {
  return unwrap(await client.GET('/api/v1/company/history', { signal }))
}

export async function fetchTenant(client: ApiClient, signal?: AbortSignal) {
  return unwrap(await client.GET('/api/v1/tenant', { signal }))
}

/** What the shell shows about the tenant; `undefined` while loading or if it cannot be read. */
export function useTenant(): Tenant | undefined {
  const api = useApi()
  const query = useQuery({
    queryKey: ['tenant'],
    queryFn: ({ signal }) => fetchTenant(api, signal),
  })
  return query.data
}

const VERSION_KEYS = ['id', 'version', 'valid_from', 'valid_to', 'changed_by'] as const

/** The editable data of a stored version (what `PUT` expects): everything but the version metadata and the id. */
export function dataOf<T extends VersionMeta & { id?: string }>(
  version: T,
): Omit<T, (typeof VERSION_KEYS)[number]> {
  const data: Record<string, unknown> = { ...version }
  for (const key of VERSION_KEYS) delete data[key]
  return data as Omit<T, (typeof VERSION_KEYS)[number]>
}
