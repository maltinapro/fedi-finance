import { useQuery } from '@tanstack/react-query'
import { useEffect } from 'react'
import { Link, useNavigate } from 'react-router'
import { useApi } from '../api/ApiProvider.tsx'
import { fetchCompany } from '../api/masterdata.ts'
import { useAccess } from '../auth/Access.tsx'
import { Card, EmptyState } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { SetupCompletedSnackbar } from './setup/SetupCompletedSnackbar.tsx'
import {
  isSetupDeferred,
  markSetupRedirected,
  needsSetup,
  setupRedirectDone,
} from './setup/setupState.ts'

export function Home() {
  const { t } = useI18n()
  const { me, can } = useAccess()
  const api = useApi()
  const navigate = useNavigate()
  const manage = can('settings.manage')
  const company = useQuery({
    queryKey: ['company'],
    queryFn: ({ signal }) => fetchCompany(api, signal),
    enabled: manage,
  })
  // Owners of a company that is not set up yet go to the wizard once after login (E04-02), unless deferred.
  const mayRedirect = manage && !setupRedirectDone() && !isSetupDeferred()
  const redirect = mayRedirect && company.isSuccess && needsSetup(company.data)
  const waiting = mayRedirect && company.isPending

  useEffect(() => {
    if (!redirect) return
    markSetupRedirected()
    void navigate('/setup', { replace: true })
  }, [redirect, navigate])

  if (waiting || redirect) return <EmptyState tone="loading" title={t('list.loading')} />

  const name = me.name ?? me.username ?? me.email ?? me.subject
  return (
    <>
      <h1>{t('home.welcome', { name })}</h1>
      <p className="page-lead">{t('home.intro')}</p>
      {manage && company.isSuccess && needsSetup(company.data) && (
        <Card tone="primary" heading={t('setup.home.title')}>
          <p>{t('setup.home.text')}</p>
          <Link className="ui-button ui-button-filled" to="/setup">
            {t('setup.start')}
          </Link>
        </Card>
      )}
      <Card tone="primary" heading={t('home.nextSteps')}>
        <p>{t('home.nextStepsText')}</p>
      </Card>
      <SetupCompletedSnackbar />
    </>
  )
}
