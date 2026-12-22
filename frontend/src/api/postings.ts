import type { ApiClient } from './client.ts'
import { unwrap } from './errors.ts'
import type { components } from './schema.d.ts'

type Schemas = components['schemas']

export type Posting = Schemas['Posting']
export type PostingPage = Schemas['PostingPage']
export type PostingSide = Schemas['PostingSide']
export type NewPosting = Schemas['NewPosting']
export type FiscalYear = Schemas['FiscalYear']
export type PostingRule = Schemas['PostingRule']
export type NewPostingRule = Schemas['NewPostingRule']
export type RuleStatus = Schemas['RuleStatus']
export type RuleDecision = 'approve' | 'reject' | 'retire'

export const RULE_STATUSES: readonly RuleStatus[] = ['proposed', 'active', 'rejected', 'retired']

export const POSTINGS_KEY = ['postings'] as const
export const FISCAL_YEAR_KEY = ['fiscal-year'] as const
export const RULES_KEY = ['posting-rules'] as const

export interface PostingQuery {
  fiscal_year?: number
  period?: number
  page?: number
  per_page?: number
}

/** E06-02: the journal, newest first. */
export async function listPostings(client: ApiClient, query: PostingQuery, signal?: AbortSignal) {
  return unwrap(await client.GET('/api/v1/postings', { params: { query }, signal }))
}

/** Posts a balanced entry; it cannot be changed afterwards. */
export async function createPosting(client: ApiClient, body: NewPosting) {
  return unwrap(await client.POST('/api/v1/postings', { body }))
}

/** The fiscal year of the company (default: the current one); 409 while the company is not set up. */
export async function getFiscalYear(client: ApiClient, year?: number, signal?: AbortSignal) {
  return unwrap(await client.GET('/api/v1/fiscal-year', { params: { query: { year } }, signal }))
}

export async function listRules(
  client: ApiClient,
  query: { status?: RuleStatus; page?: number; per_page?: number },
  signal?: AbortSignal,
) {
  return unwrap(await client.GET('/api/v1/posting-rules', { params: { query }, signal }))
}

export async function createRule(client: ApiClient, body: NewPostingRule) {
  return unwrap(await client.POST('/api/v1/posting-rules', { body }))
}

/** Approve or reject a proposal, or switch an active rule off. */
export async function decideRule(client: ApiClient, id: string, decision: RuleDecision) {
  const params = { path: { id } }
  if (decision === 'approve') {
    return unwrap(await client.POST('/api/v1/posting-rules/{id}/approve', { params }))
  }
  if (decision === 'reject') {
    return unwrap(await client.POST('/api/v1/posting-rules/{id}/reject', { params }))
  }
  return unwrap(await client.POST('/api/v1/posting-rules/{id}/retire', { params }))
}

/** The approved rule the engine applies to a booking with this text and counterparty, if any. */
export async function matchRule(
  client: ApiClient,
  query: { text: string; counterparty?: string },
  signal?: AbortSignal,
) {
  return unwrap(await client.GET('/api/v1/posting-rules/match', { params: { query }, signal }))
}
