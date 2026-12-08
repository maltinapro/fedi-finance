/** Runtime configuration of the app, served as `/config.json` next to the static bundle (see docs/frontend.md). */
export interface AppConfig {
  /** OIDC issuer: the Keycloak realm of the tenant, e.g. `https://id.example.com/realms/acme`. */
  authority: string
  /** Public OIDC client (Authorization Code + PKCE); no secret in the browser. */
  clientId: string
  /** Base URL of the API; empty means the origin of the app (reverse proxy / Vite proxy). */
  apiBaseUrl: string
}

export const DEV_CONFIG: AppConfig = {
  authority: 'http://localhost:8081/realms/dev',
  clientId: 'fedifinance-app',
  apiBaseUrl: '',
}

export function parseConfig(value: unknown): AppConfig {
  if (typeof value !== 'object' || value === null) throw new Error('config.json must be an object')
  const { authority, clientId, apiBaseUrl = '' } = value as Record<string, unknown>
  if (typeof authority !== 'string' || authority === '')
    throw new Error('config.json: "authority" is required')
  if (typeof clientId !== 'string' || clientId === '')
    throw new Error('config.json: "clientId" is required')
  if (typeof apiBaseUrl !== 'string') throw new Error('config.json: "apiBaseUrl" must be a string')
  return { authority, clientId, apiBaseUrl: apiBaseUrl.replace(/\/+$/, '') }
}

export async function loadConfig(fetchFn: typeof fetch = fetch): Promise<AppConfig> {
  let response: Response
  try {
    response = await fetchFn('/config.json', { cache: 'no-store' })
  } catch (error) {
    if (import.meta.env.DEV) return DEV_CONFIG
    throw error
  }
  if (!response.ok) {
    if (import.meta.env.DEV && response.status === 404) return DEV_CONFIG
    throw new Error(`config.json: HTTP ${response.status}`)
  }
  return parseConfig(await response.json())
}
