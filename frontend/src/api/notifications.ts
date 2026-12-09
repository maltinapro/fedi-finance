import { useQuery } from '@tanstack/react-query'
import { useApi } from './ApiProvider.tsx'
import type { ApiClient } from './client.ts'
import { unwrap } from './errors.ts'
import type { components } from './schema.d.ts'

export type Notification = components['schemas']['Notification']
export type NotificationPage = components['schemas']['NotificationPage']

export const NOTIFICATIONS_KEY = ['notifications'] as const
const POLL_MS = 60_000
const PANEL_SIZE = 20

export async function listNotifications(client: ApiClient, signal?: AbortSignal) {
  return unwrap(
    await client.GET('/api/v1/notifications', {
      params: { query: { page: 1, per_page: PANEL_SIZE } },
      signal,
    }),
  )
}

export async function markNotificationRead(client: ApiClient, id: string) {
  unwrap(await client.POST('/api/v1/notifications/{id}/read', { params: { path: { id } } }))
}

export async function markAllNotificationsRead(client: ApiClient) {
  return unwrap(await client.POST('/api/v1/notifications/read-all'))
}

/** The newest notifications and the unread count; refreshed every minute and when the window gets focus. */
export function useNotifications() {
  const api = useApi()
  return useQuery({
    queryKey: NOTIFICATIONS_KEY,
    queryFn: ({ signal }) => listNotifications(api, signal),
    refetchInterval: POLL_MS,
    refetchOnWindowFocus: 'always',
  })
}
