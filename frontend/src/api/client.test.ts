import { describe, expect, it, vi } from 'vitest'
import { createApiClient, retryingFetch } from './client.ts'
import { NetworkError } from './errors.ts'

const request = (method = 'GET') => new Request('http://api.test/x', { method })
const TOKEN = 'test-token'
const fast = { baseDelayMs: 0 }

describe('retryingFetch', () => {
  it('retries reads on 503 and returns the first good answer', async () => {
    const fetchImpl = vi
      .fn<(r: Request) => Promise<Response>>()
      .mockResolvedValueOnce(new Response(null, { status: 503 }))
      .mockResolvedValueOnce(new Response('ok'))
    const response = await retryingFetch(fetchImpl, fast)(request())
    expect(await response.text()).toBe('ok')
    expect(fetchImpl).toHaveBeenCalledTimes(2)
  })

  it('gives up after the retries and returns the last error status', async () => {
    const fetchImpl = vi.fn(async () => new Response(null, { status: 502 }))
    const response = await retryingFetch(fetchImpl, { retries: 2, ...fast })(request())
    expect(response.status).toBe(502)
    expect(fetchImpl).toHaveBeenCalledTimes(3)
  })

  it('turns a persistent network failure into a NetworkError', async () => {
    const fetchImpl = vi.fn(async () => Promise.reject(new TypeError('offline')))
    await expect(
      retryingFetch(fetchImpl, { retries: 1, ...fast })(request()),
    ).rejects.toBeInstanceOf(NetworkError)
    expect(fetchImpl).toHaveBeenCalledTimes(2)
  })

  it('never retries writes', async () => {
    const fetchImpl = vi.fn(async () => new Response(null, { status: 503 }))
    const response = await retryingFetch(fetchImpl, fast)(request('POST'))
    expect(response.status).toBe(503)
    expect(fetchImpl).toHaveBeenCalledTimes(1)
  })

  it('does not retry client errors', async () => {
    const fetchImpl = vi.fn(async () => new Response(null, { status: 404 }))
    await retryingFetch(fetchImpl, fast)(request())
    expect(fetchImpl).toHaveBeenCalledTimes(1)
  })
})

describe('createApiClient', () => {
  it('sends the bearer token', async () => {
    const seen: string[] = []
    const client = createApiClient({
      baseUrl: 'http://api.test',
      getAccessToken: async () => TOKEN,
      fetch: async (r) => {
        seen.push(r.headers.get('Authorization') ?? '', new URL(r.url).pathname)
        return Response.json({ subject: 's', roles: [], permissions: [] })
      },
    })
    const { data } = await client.GET('/api/v1/me')
    expect(data?.subject).toBe('s')
    expect(seen).toEqual([['Bearer', TOKEN].join(' '), '/api/v1/me'])
  })

  it('sends no Authorization header without a token', async () => {
    let header: string | null = 'unset'
    const client = createApiClient({
      baseUrl: 'http://api.test',
      getAccessToken: async () => null,
      fetch: async (r) => {
        header = r.headers.get('Authorization')
        return Response.json({ subject: 's', roles: [], permissions: [] })
      },
    })
    await client.GET('/api/v1/me')
    expect(header).toBeNull()
  })
})
