import type { ApiClient } from './client.ts'
import { unwrap } from './errors.ts'
import type { components } from './schema.d.ts'

export type VatCheckResult = components['schemas']['VatCheckResult']
export type VatOutcome = components['schemas']['Outcome']

export async function checkVatId(client: ApiClient, vatId: string, partnerId?: string) {
  return unwrap(
    await client.POST('/api/v1/vat-checks', {
      body: { vat_id: vatId.trim(), partner_id: partnerId ?? null },
    }),
  )
}

export async function vatCheckHistory(client: ApiClient, partnerId: string, signal?: AbortSignal) {
  return unwrap(
    await client.GET('/api/v1/vat-checks', {
      params: { query: { partner_id: partnerId } },
      signal,
    }),
  )
}
