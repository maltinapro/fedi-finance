import type { ApiClient } from './client.ts'
import { unwrap } from './errors.ts'
import type { components } from './schema.d.ts'

type Schemas = components['schemas']

export type Account = Schemas['Account']
export type AccountKind = Schemas['AccountKind']
export type AccountPage = Schemas['AccountPage']
export type NewAccount = Schemas['NewAccount']
export type AccountUpdate = Schemas['AccountUpdate']
export type ChartImported = Schemas['ChartImported']
export type ChartReset = Schemas['ChartReset']
export type ChartOfAccounts = Schemas['ChartOfAccounts']

/** Every kind of account, in the order of a balance sheet followed by the income statement. */
export const ACCOUNT_KINDS: readonly AccountKind[] = [
  'asset',
  'liability',
  'equity',
  'revenue',
  'expense',
  'statistical',
]

export const ACCOUNTS_KEY = ['accounts'] as const

export interface AccountQuery {
  search?: string
  type?: AccountKind
  include_inactive?: boolean
  page?: number
  per_page?: number
}

/** E06-01: accounts of the chart, ordered by number; inactive ones only with `include_inactive`. */
export async function listAccounts(client: ApiClient, query: AccountQuery, signal?: AbortSignal) {
  const search = query.search?.trim() || undefined
  return unwrap(
    await client.GET('/api/v1/accounts', { params: { query: { ...query, search } }, signal }),
  )
}

/** All active accounts (for the account choice of postings and rules). */
export async function listActiveAccounts(client: ApiClient, signal?: AbortSignal) {
  const items: Account[] = []
  for (let page = 1; ; page += 1) {
    const result = await listAccounts(client, { page, per_page: 100 }, signal)
    items.push(...result.items)
    if (result.items.length === 0 || items.length >= result.total) return items
  }
}

export async function createAccount(client: ApiClient, body: NewAccount) {
  return unwrap(await client.POST('/api/v1/accounts', { body }))
}

/** The number, the standard chart and the creator cannot be changed. */
export async function updateAccount(client: ApiClient, number: string, body: AccountUpdate) {
  return unwrap(
    await client.PUT('/api/v1/accounts/{number}', { params: { path: { number } }, body }),
  )
}

/** Imports a standard chart; without `chart` the one of the company's tax profile is used. */
export async function importChart(client: ApiClient, chart: ChartOfAccounts | null) {
  return unwrap(await client.POST('/api/v1/accounts/import', { body: { chart } }))
}

/** Deletes all accounts, e.g. to switch to the other standard chart; refused (409) once postings exist. */
export async function resetChart(client: ApiClient) {
  return unwrap(await client.DELETE('/api/v1/accounts'))
}
