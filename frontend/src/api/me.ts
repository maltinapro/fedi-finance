import type { components } from './schema.d.ts'
import type { ApiClient } from './client.ts'
import { unwrap } from './errors.ts'

export type Me = components['schemas']['Me']

export async function fetchMe(client: ApiClient, signal?: AbortSignal): Promise<Me> {
  return unwrap(await client.GET('/api/v1/me', { signal }))
}
