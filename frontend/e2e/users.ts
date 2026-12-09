/** Development users of the Rauthy of the dev stack (`deploy/dev/rauthy/users.json`, e-mail `<user>@dev.localhost`); local-only credentials. */
export const PASSWORD = 'dev-password-1234'

export type DevUser =
  'owner' | 'accountant' | 'clerk' | 'reader' | 'tax-advisor' | 'auditor' | 'norole'

export const OWNER_STATE = '.auth/owner.json'
