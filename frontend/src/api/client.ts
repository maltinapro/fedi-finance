import createClient, { type Middleware } from 'openapi-fetch'
import { NetworkError } from './errors.ts'
import type { paths } from './schema.d.ts'

const RETRYABLE_STATUS = new Set([502, 503, 504])
const IDEMPOTENT_METHODS = new Set(['GET', 'HEAD'])

export interface RetryOptions {
  /** Retries after the first attempt. */
  retries?: number
  /** Delay before the first retry; doubles with every further one. */
  baseDelayMs?: number
}

/**
 * Wraps `fetch`: network errors surface as `NetworkError`; reads (GET/HEAD) are retried with exponential backoff on
 * network errors and 502/503/504. Writes are never retried (they are not idempotent).
 */
export function retryingFetch(
  fetchImpl: (input: Request) => Promise<Response>,
  { retries = 2, baseDelayMs = 250 }: RetryOptions = {},
): (input: Request) => Promise<Response> {
  return async (input) => {
    const attempts = IDEMPOTENT_METHODS.has(input.method) ? retries : 0
    for (let attempt = 0; ; attempt++) {
      const last = attempt >= attempts
      try {
        const response = await fetchImpl(last ? input : input.clone())
        if (last || !RETRYABLE_STATUS.has(response.status)) return response
      } catch (error) {
        if (input.signal.aborted) throw error
        if (last) throw new NetworkError(error)
      }
      await new Promise((resolve) => setTimeout(resolve, baseDelayMs * 2 ** attempt))
    }
  }
}

export interface ApiClientOptions {
  baseUrl: string
  /** Current access token; `null` sends the request without credentials. */
  getAccessToken: () => Promise<string | null>
  fetch?: (input: Request) => Promise<Response>
  retry?: RetryOptions
}

export function createApiClient({
  baseUrl,
  getAccessToken,
  fetch: fetchImpl,
  retry,
}: ApiClientOptions) {
  const client = createClient<paths>({
    baseUrl,
    fetch: retryingFetch(fetchImpl ?? ((request) => globalThis.fetch(request)), retry),
  })
  const bearer: Middleware = {
    async onRequest({ request }) {
      const token = await getAccessToken()
      if (token) request.headers.set('Authorization', 'Bearer ' + token)
      return request
    },
  }
  client.use(bearer)
  return client
}

export type ApiClient = ReturnType<typeof createApiClient>
