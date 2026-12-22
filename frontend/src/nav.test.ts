import { describe, expect, it } from 'vitest'
import { accessOf } from './auth/permissions.ts'
import { MORE_ENTRIES, NAV_ITEMS, visible } from './nav.ts'
import { translate } from './i18n/messages.ts'

const paths = (roles: string[], permissions: string[]) =>
  visible(NAV_ITEMS, accessOf({ roles, permissions }).can).map((item) => item.path)

describe('navigation by permission', () => {
  it('shows only Home and More without any permission', () => {
    expect(paths([], [])).toEqual(['/', '/more'])
  })

  it('shows accounting for either bookings or reports', () => {
    expect(paths([], ['reports.read'])).toContain('/accounting')
    expect(paths([], ['bookings.read'])).toContain('/accounting')
  })

  it('shows every area to a reader of everything', () => {
    expect(paths([], ['documents.read', 'masterdata.read', 'bookings.read'])).toEqual([
      '/',
      '/documents',
      '/partners',
      '/accounting',
      '/more',
    ])
  })

  it('shows administration entries only with the permission', () => {
    const keys = (permissions: string[]) =>
      visible(MORE_ENTRIES, accessOf({ roles: [], permissions }).can).map((entry) => entry.key)
    expect(keys([])).toEqual(['manual'])
    expect(keys(['users.manage', 'exports.create'])).toEqual(['users', 'export', 'manual'])
  })

  it('links the company entry to its page for everybody who may read master data', () => {
    const entries = visible(
      MORE_ENTRIES,
      accessOf({ roles: [], permissions: ['masterdata.read'] }).can,
    )
    expect(entries.map((entry) => [entry.key, entry.path])).toEqual([
      ['company', '/more/company'],
      ['manual', undefined],
    ])
  })

  it('links the manual to the static pages in the language of the interface', () => {
    const manual = MORE_ENTRIES.find((entry) => entry.key === 'manual')
    expect(manual?.staticHref?.('de')).toBe('/handbuch/')
    expect(manual?.staticHref?.('en')).toBe('/en/manual/')
  })

  it('has a label in both languages for every destination', () => {
    for (const item of NAV_ITEMS) {
      expect(translate('de', item.label)).not.toBe('')
      expect(translate('en', item.label)).not.toBe('')
    }
  })
})
