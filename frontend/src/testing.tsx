import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render } from '@testing-library/react'
import type { ReactElement } from 'react'
import { MemoryRouter } from 'react-router'
import { vi } from 'vitest'
import { I18nProvider } from './i18n/I18nProvider.tsx'

export interface Reply {
  status?: number
  body?: unknown
}

type Handler = (options: { params?: Record<string, unknown>; body?: unknown }) => Reply

/**
 * Stand-in for the openapi-fetch client in component tests: handlers by `"METHOD /path"`, replies are the response
 * body (status 200) or `{ status, body }`; unhandled calls answer 404.
 */
export function fakeClient(handlers: Record<string, Handler | Reply>) {
  const call = (method: string) =>
    vi.fn((path: string, options: { params?: Record<string, unknown>; body?: unknown } = {}) => {
      const handler = handlers[`${method} ${path}`]
      const reply = typeof handler === 'function' ? handler(options) : (handler ?? { status: 404 })
      const status = reply.status ?? 200
      const response = new Response(null, { status })
      return Promise.resolve(
        status < 400 ? { data: reply.body, response } : { error: reply.body, response },
      )
    })
  return { GET: call('GET'), POST: call('POST'), PUT: call('PUT'), DELETE: call('DELETE') }
}

export function problem(status: number, fields: Record<string, string> = {}): Reply {
  return {
    status,
    body: {
      type: 'about:blank',
      title: status === 422 ? 'Validation failed' : 'Problem',
      status,
      errors: Object.entries(fields).map(([field, message]) => ({ field, message })),
    },
  }
}

export function renderPage(ui: ReactElement, { route = '/' }: { route?: string } = {}) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider initial="de">
        <MemoryRouter initialEntries={[route]}>{ui}</MemoryRouter>
      </I18nProvider>
    </QueryClientProvider>,
  )
}
