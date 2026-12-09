import type { ApiClient } from './client.ts'
import { unwrap } from './errors.ts'
import type { components } from './schema.d.ts'

type Schemas = components['schemas']

export type ImportReport = Schemas['ImportReport']
export type RowReport = Schemas['RowReport']
export type PdfcraftReport = Schemas['PdfcraftReport']
export type CompanyOutcome = Schemas['CompanyOutcome']

export function readText(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result))
    reader.onerror = () => reject(reader.error ?? new Error('read failed'))
    reader.readAsText(file)
  })
}

export type Backup = Record<string, never>

/** Parses the content of a PDFCraft backup; `null` if it is not a JSON object. */
export function parseBackup(text: string): Backup | null {
  try {
    const value: unknown = JSON.parse(text)
    return typeof value === 'object' && value !== null && !Array.isArray(value)
      ? (value as Backup)
      : null
  } catch {
    return null
  }
}

export async function importPdfcraft(
  client: ApiClient,
  body: { backup: Backup; dry_run: boolean; overwrite_company: boolean },
) {
  return unwrap(await client.POST('/api/v1/import/pdfcraft', { body }))
}

export async function importPartnersCsv(client: ApiClient, csv: string, dryRun: boolean) {
  return unwrap(await client.POST('/api/v1/partners/import', { body: { csv, dry_run: dryRun } }))
}

/** The partners as a CSV file (needs the bearer token, so it goes through the API client and not a plain link). */
export async function exportPartnersCsv(client: ApiClient): Promise<Blob> {
  return unwrap(await client.GET('/api/v1/partners/export', { parseAs: 'blob' }))
}

export function saveBlob(filename: string, blob: Blob) {
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = filename
  link.click()
  URL.revokeObjectURL(url)
}
