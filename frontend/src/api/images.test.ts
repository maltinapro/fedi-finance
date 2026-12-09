import { describe, expect, it } from 'vitest'
import { createApiClient } from './client.ts'
import { ApiError } from './errors.ts'
import {
  deleteCompanyImage,
  fetchTenantLogo,
  imageFileProblem,
  MAX_IMAGE_BYTES,
  uploadCompanyImage,
} from './images.ts'

const TOKEN = 'test-token'

function recordingClient(reply: () => Response) {
  const seen: Request[] = []
  const client = createApiClient({
    baseUrl: 'http://api.test',
    getAccessToken: async () => TOKEN,
    fetch: async (request) => {
      seen.push(request)
      return reply()
    },
  })
  return { client, seen }
}

const company = { id: 'c1', version: 2, name: 'Acme GmbH' }

describe('company images', () => {
  it('accepts PNG and JPEG up to 1 MiB only', () => {
    const file = (type: string, size: number) => new File([new Uint8Array(size)], 'x', { type })
    expect(imageFileProblem(file('image/png', 10))).toBeNull()
    expect(imageFileProblem(file('image/jpeg', MAX_IMAGE_BYTES))).toBeNull()
    expect(imageFileProblem(file('image/gif', 10))).toBe('type')
    expect(imageFileProblem(file('image/svg+xml', 10))).toBe('type')
    expect(imageFileProblem(file('image/png', MAX_IMAGE_BYTES + 1))).toBe('size')
  })

  it('uploads the file as the raw body with its content type and the bearer token', async () => {
    const { client, seen } = recordingClient(() => Response.json(company))
    const file = new File([new Uint8Array([0x89, 0x50, 0x4e, 0x47])], 'logo.png', {
      type: 'image/png',
    })
    expect(await uploadCompanyImage(client, 'logo', file)).toEqual(company)
    const [request] = seen
    expect(request!.method).toBe('PUT')
    expect(new URL(request!.url).pathname).toBe('/api/v1/company/logo')
    expect(request!.headers.get('Content-Type')).toBe('image/png')
    expect(request!.headers.get('Authorization')).toBe(['Bearer', TOKEN].join(' '))
    expect(new Uint8Array(await request!.arrayBuffer())).toEqual(
      new Uint8Array([0x89, 0x50, 0x4e, 0x47]),
    )
  })

  it('removes the signature with DELETE', async () => {
    const { client, seen } = recordingClient(() => Response.json(company))
    await deleteCompanyImage(client, 'signature')
    expect(seen[0]!.method).toBe('DELETE')
    expect(new URL(seen[0]!.url).pathname).toBe('/api/v1/company/signature')
  })

  it('reports the status of a failed upload', async () => {
    const { client } = recordingClient(
      () =>
        new Response(JSON.stringify({ title: 'Storage unavailable', status: 503 }), {
          status: 503,
          headers: { 'Content-Type': 'application/problem+json' },
        }),
    )
    const file = new File(['x'], 'logo.jpg', { type: 'image/jpeg' })
    const error = await uploadCompanyImage(client, 'logo', file).catch((e: unknown) => e)
    expect(error).toBeInstanceOf(ApiError)
    expect((error as ApiError).status).toBe(503)
  })

  it('loads the tenant logo from its URL as a blob', async () => {
    const { client, seen } = recordingClient(
      () => new Response(new Blob(['png'], { type: 'image/png' })),
    )
    const blob = await fetchTenantLogo(client, '/api/v1/tenant/logo?v=9f86d0')
    expect(await blob.text()).toBe('png')
    const url = new URL(seen[0]!.url)
    expect(url.pathname).toBe('/api/v1/tenant/logo')
    expect(url.searchParams.get('v')).toBe('9f86d0')
    expect(seen[0]!.headers.get('Authorization')).toBe(['Bearer', TOKEN].join(' '))
  })
})
