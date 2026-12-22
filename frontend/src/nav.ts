import type { Permission } from './auth/permissions.ts'
import type { AppIconName } from './design'
import type { ShellIconName } from './components/icons.tsx'
import type { Locale, MessageKey } from './i18n/messages.ts'
import { manualHref } from './lib/manual.ts'

export interface NavItem {
  path: string
  label: MessageKey
  icon: AppIconName | ShellIconName
  /** Shown if the identity holds at least one of these permissions; none means everybody. */
  permissions: Permission[]
}

/** Top-level destinations: tabs in the header from 840 px, bottom navigation below. */
export const NAV_ITEMS: readonly NavItem[] = [
  { path: '/', label: 'nav.home', icon: 'home', permissions: [] },
  {
    path: '/documents',
    label: 'nav.documents',
    icon: 'documents',
    permissions: ['documents.read'],
  },
  { path: '/partners', label: 'nav.partners', icon: 'customers', permissions: ['masterdata.read'] },
  {
    path: '/accounting',
    label: 'nav.accounting',
    icon: 'accounting',
    permissions: ['bookings.read', 'reports.read'],
  },
  { path: '/more', label: 'nav.more', icon: 'more', permissions: [] },
]

export interface MoreEntry {
  key: string
  label: MessageKey
  permissions: Permission[]
  /** Route of the page; entries without one are announced as "coming soon". */
  path?: string
  /** Static page outside the app (the generated manual), chosen by the language of the user interface. */
  staticHref?: (locale: Locale) => string
}

/** Entries of the "More" page; entries without a `path` belong to modules that follow in later epics. */
export const MORE_ENTRIES: readonly MoreEntry[] = [
  { key: 'users', label: 'more.users', permissions: ['users.manage'] },
  {
    key: 'company',
    label: 'more.company',
    permissions: ['masterdata.read'],
    path: '/more/company',
  },
  { key: 'export', label: 'more.export', permissions: ['exports.create'] },
  { key: 'manual', label: 'more.manual', permissions: [], staticHref: manualHref },
]

export function visible<T extends { permissions: Permission[] }>(
  items: readonly T[],
  can: (...permissions: Permission[]) => boolean,
): T[] {
  return items.filter((item) => can(...item.permissions))
}
