import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { createContext, useContext, useEffect, useMemo, type ReactNode } from 'react'
import { useAuth } from '../auth/AuthProvider.tsx'
import type { AppConfig } from '../config.ts'
import { createApiClient, type ApiClient } from './client.ts'
import { ApiError } from './errors.ts'

const ApiContext = createContext<ApiClient | null>(null)

export function ApiProvider({ config, children }: { config: AppConfig; children: ReactNode }) {
  const auth = useAuth()
  const { getAccessToken, login } = auth

  const client = useMemo(
    () => createApiClient({ baseUrl: config.apiBaseUrl, getAccessToken }),
    [config.apiBaseUrl, getAccessToken],
  )

  const queryClient = useMemo(
    () =>
      new QueryClient({
        defaultOptions: {
          queries: {
            staleTime: 30_000,
            refetchOnWindowFocus: false,
            // Only transport problems are retried (and those already inside the fetch); never a 4xx answer.
            retry: false,
          },
        },
      }),
    [],
  )

  // An expired session that cannot be renewed: sign in again and come back to this page.
  useEffect(
    () =>
      queryClient.getQueryCache().subscribe((event) => {
        const error =
          event.type === 'updated' ? event.action.type === 'error' && event.action.error : null
        if (error instanceof ApiError && error.status === 401) {
          void login(window.location.pathname + window.location.search)
        }
      }),
    [queryClient, login],
  )

  return (
    <QueryClientProvider client={queryClient}>
      <ApiContext.Provider value={client}>{children}</ApiContext.Provider>
    </QueryClientProvider>
  )
}

export function useApi(): ApiClient {
  const value = useContext(ApiContext)
  if (!value) throw new Error('useApi needs an <ApiProvider>')
  return value
}
