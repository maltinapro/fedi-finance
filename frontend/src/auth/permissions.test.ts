import { describe, expect, it } from 'vitest'
import { accessOf, isRole } from './permissions.ts'

describe('accessOf', () => {
  const access = accessOf({ roles: ['clerk'], permissions: ['documents.read', 'documents.write'] })

  it('allows what is granted', () => {
    expect(access.can('documents.read')).toBe(true)
    expect(access.can('bookings.read', 'documents.write')).toBe(true)
  })

  it('denies what is not granted', () => {
    expect(access.can('users.manage')).toBe(false)
    expect(access.can('bookings.read', 'reports.read')).toBe(false)
  })

  it('treats no requirement as open to everybody', () => {
    expect(access.can()).toBe(true)
  })

  it('knows the roles', () => {
    expect(access.hasRole('clerk')).toBe(true)
    expect(access.hasRole('owner')).toBe(false)
    expect(isRole('tax-advisor')).toBe(true)
    expect(isRole('offline_access')).toBe(false)
  })
})
