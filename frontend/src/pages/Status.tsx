import { useNavigate } from 'react-router'
import { useAuth } from '../auth/AuthProvider.tsx'
import { Button, EmptyState } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'

export function NotFound() {
  const { t } = useI18n()
  const navigate = useNavigate()
  return (
    <EmptyState icon="search" title={t('error.notFoundTitle')} text={t('error.notFoundText')}>
      <Button onClick={() => void navigate('/')}>{t('error.backHome')}</Button>
    </EmptyState>
  )
}

/** Shown after the logout at the identity provider; does not sign in again by itself. */
export function SignedOut() {
  const { t } = useI18n()
  const { login } = useAuth()
  return (
    <main className="page-center">
      <EmptyState icon="check" title={t('signedOut.title')} text={t('signedOut.text')}>
        <Button onClick={() => void login('/')}>{t('signedOut.login')}</Button>
      </EmptyState>
    </main>
  )
}
