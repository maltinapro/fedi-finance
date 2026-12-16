import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useEffect, useId, useRef, useState } from 'react'
import { useNavigate } from 'react-router'
import { useApi } from '../api/ApiProvider.tsx'
import {
  markAllNotificationsRead,
  markNotificationRead,
  NOTIFICATIONS_KEY,
  useNotifications,
  type Notification,
} from '../api/notifications.ts'
import { Button } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { MESSAGES, type MessageKey } from '../i18n/messages.ts'
import { ShellIcon } from './icons.tsx'

/** Text of a notification by kind; unknown kinds fall back to the (English) title from the server. */
function textOf(
  item: Notification,
  t: (key: MessageKey, params?: Record<string, string | number>) => string,
): string {
  const key = `notification.kind.${item.kind}` as MessageKey
  return key in MESSAGES.de ? t(key, { domain: item.entity_id ?? '' }) : item.title
}

/** Header bell with the unread count (E04-14); polls via `useNotifications`. */
export function NotificationBell() {
  const { t, formatDateTime } = useI18n()
  const api = useApi()
  const navigate = useNavigate()
  const queryClient = useQueryClient()
  const query = useNotifications()
  const [open, setOpen] = useState(false)
  const root = useRef<HTMLDivElement>(null)
  const panelId = useId()
  const unread = query.data?.unread ?? 0

  useEffect(() => {
    if (!open) return
    const onPointer = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false)
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false)
    }
    document.addEventListener('pointerdown', onPointer)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('pointerdown', onPointer)
      document.removeEventListener('keydown', onKey)
    }
  }, [open])

  const refresh = () => void queryClient.invalidateQueries({ queryKey: NOTIFICATIONS_KEY })
  const markRead = useMutation({
    mutationFn: (id: string) => markNotificationRead(api, id),
    onSuccess: refresh,
  })
  const markAll = useMutation({
    mutationFn: () => markAllNotificationsRead(api),
    onSuccess: refresh,
  })

  const choose = (item: Notification) => {
    if (!item.read) markRead.mutate(item.id)
    if (item.entity_type === 'partner' && item.entity_id) {
      setOpen(false)
      void navigate(`/partners?partner=${encodeURIComponent(item.entity_id)}`)
    } else if (item.entity_type === 'federation_link' && item.entity_id) {
      setOpen(false)
      void navigate(`/partners?tab=links&link=${encodeURIComponent(item.entity_id)}`)
    }
  }

  return (
    <div className="notif" ref={root}>
      <button
        type="button"
        className="notif-button"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={
          unread > 0
            ? `${t('notifications.open')} (${t('notifications.unreadCount', { count: unread })})`
            : t('notifications.open')
        }
        onClick={() => setOpen((value) => !value)}
      >
        <ShellIcon name="bell" />
        {unread > 0 && (
          <span className="notif-badge" aria-hidden="true">
            {unread > 99 ? '99+' : unread}
          </span>
        )}
      </button>
      {open && (
        <section id={panelId} className="notif-panel" aria-label={t('notifications.title')}>
          <div className="notif-head">
            <h2>{t('notifications.title')}</h2>
            <Button
              variant="text"
              disabled={unread === 0 || markAll.isPending}
              onClick={() => markAll.mutate()}
            >
              {t('notifications.markAll')}
            </Button>
          </div>
          {query.isError ? (
            <p className="field-error">{t('notifications.failed')}</p>
          ) : !query.data || query.data.items.length === 0 ? (
            <p className="notif-empty">{t('notifications.none')}</p>
          ) : (
            <ul className="notif-list">
              {query.data.items.map((item) => (
                <li key={item.id}>
                  <button
                    type="button"
                    className={`notif-item${item.read ? '' : ' notif-unread'}`}
                    onClick={() => choose(item)}
                  >
                    <span>{textOf(item, t)}</span>
                    <span className="menu-caption">
                      {item.read ? '' : `${t('notifications.unread')} · `}
                      {formatDateTime(item.created_at)}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
    </div>
  )
}
