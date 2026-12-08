import { useEffect, type ReactNode } from 'react'
import { EmptyState, Button } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { useAuth } from './AuthProvider.tsx'

/** Sends anonymous visitors to Keycloak (and back to the page they asked for). */
export function RequireAuth({ children }: { children: ReactNode }) {
  const { status, login, error } = useAuth()
  const { t } = useI18n()

  useEffect(() => {
    if (status === 'unauthenticated') {
      void login(window.location.pathname + window.location.search)
    }
  }, [status, login])

  if (status === 'authenticated') return children
  if (status === 'error') {
    return (
      <main className="page-center">
        <EmptyState
          tone="error"
          title={t('auth.failedTitle')}
          text={error?.message ?? t('auth.failedText')}
        >
          <Button onClick={() => void login('/')}>{t('auth.retry')}</Button>
        </EmptyState>
      </main>
    )
  }
  return (
    <main className="page-center">
      <EmptyState
        tone="loading"
        title={status === 'loading' ? t('auth.loading') : t('auth.redirecting')}
      />
    </main>
  )
}
