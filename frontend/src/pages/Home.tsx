import { useAccess } from '../auth/Access.tsx'
import { Card } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'

export function Home() {
  const { t } = useI18n()
  const { me } = useAccess()
  const name = me.name ?? me.username ?? me.email ?? me.subject
  return (
    <>
      <h1>{t('home.welcome', { name })}</h1>
      <p className="page-lead">{t('home.intro')}</p>
      <Card tone="primary" heading={t('home.nextSteps')}>
        <p>{t('home.nextStepsText')}</p>
      </Card>
    </>
  )
}
