/** Development users of the realm `dev` (`deploy/dev/keycloak/dev-users.json`); local-only credentials. */
export const PASSWORD = 'dev-password-1234'

export type DevUser =
  'owner' | 'accountant' | 'clerk' | 'reader' | 'tax-advisor' | 'auditor' | 'norole'

export const OWNER_STATE = '.auth/owner.json'
