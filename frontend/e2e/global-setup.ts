import { chromium, type FullConfig } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import { dirname } from 'node:path'
import { loginAs } from './login.ts'
import { OWNER_STATE } from './users.ts'

const KEYCLOAK = process.env.E2E_KEYCLOAK_URL ?? 'http://localhost:8081/realms/dev'
const API = process.env.E2E_API_URL ?? 'http://localhost:8080'

async function expectReachable(
  name: string,
  hint: string,
  url: string,
  ok: (status: number) => boolean,
) {
  const response = await fetch(url).catch(() => undefined)
  if (!response || !ok(response.status)) {
    throw new Error(`${name} is not reachable at ${url}. ${hint}`)
  }
}

/** Checks the dev environment and signs in once as `owner`; tests that only need a session reuse the state. */
export default async function globalSetup(config: FullConfig): Promise<void> {
  await expectReachable(
    'Keycloak',
    'Start the dev stack with `make dev`.',
    `${KEYCLOAK}/.well-known/openid-configuration`,
    (s) => s === 200,
  )
  await expectReachable(
    'API',
    'Start the backend with `make run`.',
    `${API}/api/v1/me`,
    (s) => s === 401,
  )

  const baseURL = config.projects[0]?.use.baseURL ?? 'http://localhost:5173'
  const browser = await chromium.launch()
  try {
    const context = await browser.newContext({ baseURL })
    const page = await context.newPage()
    await loginAs(page, 'owner')
    mkdirSync(dirname(OWNER_STATE), { recursive: true })
    await context.storageState({ path: OWNER_STATE })
  } finally {
    await browser.close()
  }
}
