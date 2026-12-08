import { useQuery } from '@tanstack/react-query'
import { createContext, useContext, useMemo, type ReactNode } from 'react'
import { useApi } from '../api/ApiProvider.tsx'
import { fetchMe, type Me } from '../api/me.ts'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { EmptyState, Button } from '../design'
import { accessOf, type Access, type Permission } from './permissions.ts'

interface Identity extends Access {
  me: Me
}

const AccessContext = createContext<Identity | null>(null)

/** Loads `GET /api/v1/me` (the authority for roles and permissions) before it renders the app. */
export function AccessProvider({ children }: { children: ReactNode }) {
  const api = useApi()
  const { t } = useI18n()
  const query = useQuery({ queryKey: ['me'], queryFn: ({ signal }) => fetchMe(api, signal) })
  const me = query.data
  const value = useMemo<Identity | null>(() => (me ? { me, ...accessOf(me) } : null), [me])

  if (!value) {
    if (query.isError) {
      return (
        <main className="page-center">
          <EmptyState tone="error" title={t('me.failedTitle')} text={t('me.failedText')}>
            <Button onClick={() => void query.refetch()}>{t('me.retry')}</Button>
          </EmptyState>
        </main>
      )
    }
    return (
      <main className="page-center">
        <EmptyState tone="loading" title={t('me.loading')} />
      </main>
    )
  }
  return <AccessContext.Provider value={value}>{children}</AccessContext.Provider>
}

export function useAccess(): Identity {
  const value = useContext(AccessContext)
  if (!value) throw new Error('useAccess needs an <AccessProvider>')
  return value
}

/** Renders the children only if the identity holds one of the permissions; otherwise the forbidden page. */
export function RequirePermission({
  permissions,
  children,
}: {
  permissions: Permission[]
  children: ReactNode
}) {
  const { can } = useAccess()
  const { t } = useI18n()
  if (!can(...permissions)) {
    return (
      <EmptyState
        tone="error"
        icon="warning"
        title={t('error.forbiddenTitle')}
        text={t('error.forbiddenText')}
      />
    )
  }
  return children
}
