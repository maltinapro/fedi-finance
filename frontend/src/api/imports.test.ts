import { describe, expect, it } from 'vitest'
import { parseBackup } from './imports.ts'

describe('parseBackup', () => {
  it('accepts a JSON object', () => {
    expect(parseBackup('{"version":1}')).toEqual({ version: 1 })
  })

  it('rejects other JSON values and invalid JSON', () => {
    expect(parseBackup('[1]')).toBeNull()
    expect(parseBackup('"x"')).toBeNull()
    expect(parseBackup('null')).toBeNull()
    expect(parseBackup('{oops')).toBeNull()
  })
})
