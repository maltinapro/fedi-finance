import type { ApiClient } from './client.ts'
import { unwrap } from './errors.ts'
import type { components } from './schema.d.ts'

export type StoredImage = components['schemas']['StoredImage']
export type ImageKind = 'logo' | 'signature'

export const IMAGE_TYPES = ['image/png', 'image/jpeg'] as const
/** Upload limit of the API (1 MiB). */
export const MAX_IMAGE_BYTES = 1024 * 1024

/** Client-side check before an upload: the API accepts PNG and JPEG up to 1 MiB. */
export function imageFileProblem(file: File): 'type' | 'size' | null {
  if (!(IMAGE_TYPES as readonly string[]).includes(file.type)) return 'type'
  if (file.size > MAX_IMAGE_BYTES) return 'size'
  return null
}

const PATHS = {
  logo: '/api/v1/company/logo',
  signature: '/api/v1/company/signature',
} as const

/** Uploads the logo or signature as the raw request body; answers the new company version. */
export async function uploadCompanyImage(client: ApiClient, kind: ImageKind, file: File) {
  return unwrap(
    await client.PUT(PATHS[kind], {
      // The body is the file itself, not JSON (the generated type of a binary body is `number[]`).
      body: file as unknown as number[],
      bodySerializer: (body: unknown) => body as BodyInit,
      headers: { 'Content-Type': file.type },
    }),
  )
}

export async function deleteCompanyImage(client: ApiClient, kind: ImageKind) {
  return unwrap(await client.DELETE(PATHS[kind]))
}

/** The tenant logo from `Tenant.logo_url` (`/api/v1/tenant/logo?v=…`), fetched with the bearer token. */
export async function fetchTenantLogo(
  client: ApiClient,
  logoUrl: string,
  signal?: AbortSignal,
): Promise<Blob> {
  const v = new URL(logoUrl, 'http://localhost').searchParams.get('v') ?? undefined
  return unwrap(
    await client.GET('/api/v1/tenant/logo', {
      params: { query: { v } },
      parseAs: 'blob',
      signal,
    }),
  ) as Blob
}

export async function fetchSignature(client: ApiClient, signal?: AbortSignal): Promise<Blob> {
  return unwrap(await client.GET('/api/v1/company/signature', { parseAs: 'blob', signal })) as Blob
}
