import type { Me } from '../api/me.ts'

/** Permissions of the backend (`fedifinance_domain::auth::Permission`); the UI only shows what the API allows. */
export type Permission =
  | 'users.manage'
  | 'settings.manage'
  | 'federation.manage'
  | 'masterdata.read'
  | 'masterdata.write'
  | 'documents.read'
  | 'documents.write'
  | 'documents.release'
  | 'bookings.read'
  | 'bookings.write'
  | 'reports.read'
  | 'tax.submit'
  | 'exports.create'
  | 'audit.read'
  | 'ai.use'
  | 'ai.service'

/** Realm roles of the backend (`fedifinance_domain::auth::Role`). */
export type Role =
  'owner' | 'accountant' | 'clerk' | 'reader' | 'tax-advisor' | 'auditor' | 'ai-service'

export const ROLES: readonly Role[] = [
  'owner',
  'accountant',
  'clerk',
  'reader',
  'tax-advisor',
  'auditor',
  'ai-service',
]

export function isRole(value: string): value is Role {
  return (ROLES as readonly string[]).includes(value)
}

export interface Access {
  /** The identity holds at least one of the permissions (all, if none is given). */
  can: (...permissions: Permission[]) => boolean
  hasRole: (role: Role) => boolean
}

export function accessOf(me: Pick<Me, 'roles' | 'permissions'>): Access {
  const granted = new Set<string>(me.permissions)
  const roles = new Set<string>(me.roles)
  return {
    can: (...permissions) => permissions.length === 0 || permissions.some((p) => granted.has(p)),
    hasRole: (role) => roles.has(role),
  }
}
