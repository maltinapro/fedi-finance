import { useEffect, useState } from 'react'
import { useNavigate } from 'react-router'
import { EmptyState, Button } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { useAuth } from './AuthProvider.tsx'

/** Target of the redirect from the identity provider: redeems the authorization code, then continues at the stored path. */
export function Callback() {
  const { completeLogin, login } = useAuth()
  const { t } = useI18n()
  const navigate = useNavigate()
  const [failed, setFailed] = useState(false)

  useEffect(() => {
    let active = true
    completeLogin().then(
      (returnTo) => {
        if (active) void navigate(returnTo, { replace: true })
      },
      () => {
        if (active) setFailed(true)
      },
    )
    return () => {
      active = false
    }
  }, [completeLogin, navigate])

  // No automatic retry: a failing callback would otherwise loop between the app and the provider.
  if (failed) {
    return (
      <main className="page-center">
        <EmptyState tone="error" title={t('auth.failedTitle')} text={t('auth.failedText')}>
          <Button onClick={() => void login('/')}>{t('auth.retry')}</Button>
        </EmptyState>
      </main>
    )
  }
  return (
    <main className="page-center">
      <EmptyState tone="loading" title={t('auth.loading')} />
    </main>
  )
}
