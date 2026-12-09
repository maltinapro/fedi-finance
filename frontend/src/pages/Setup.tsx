import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef, useState } from 'react'
import { Link, useNavigate } from 'react-router'
import { useApi } from '../api/ApiProvider.tsx'
import { fetchCompany, type Company } from '../api/masterdata.ts'
import { useAccess } from '../auth/Access.tsx'
import { Banner, Button, Card, EmptyState } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { SETUP_COMPLETED_STATE } from './setup/SetupCompletedSnackbar.tsx'
import { SetupProgress } from './setup/SetupProgress.tsx'
import { deferSetup, firstOpenStep, SETUP_STEPS, taxProfileComplete } from './setup/setupState.ts'
import { BankStep, CompanyStep, ImportStep, SummaryStep, TaxStep } from './setup/steps.tsx'

/** E04-02: guided setup of the company (route `/setup`); needs `settings.manage`. */
export function Setup() {
  const { t } = useI18n()
  const { can } = useAccess()
  if (!can('settings.manage'))
    return (
      <>
        <h1>{t('setup.title')}</h1>
        <Card heading={t('setup.forbiddenTitle')}>
          <p>{t('setup.forbiddenText')}</p>
          <Link className="ui-button ui-button-tonal" to="/">
            {t('error.backHome')}
          </Link>
        </Card>
      </>
    )
  return <SetupWizard />
}

function SetupWizard() {
  const { t } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const queryClient = useQueryClient()
  const navigate = useNavigate()
  const [step, setStep] = useState<number | null>(null)
  const title = useRef<HTMLHeadingElement>(null)
  const moved = useRef(false)
  // Move the focus (and the view) to the step the user went to; `moved` is only set by explicit navigation.
  useEffect(() => {
    if (!moved.current) return
    moved.current = false
    title.current?.focus()
  })
  const company = useQuery({
    queryKey: ['company'],
    queryFn: ({ signal }) => fetchCompany(api, signal),
  })

  const header = (
    <>
      <h1>{t('setup.title')}</h1>
      <p className="page-lead">{t('setup.intro')}</p>
    </>
  )
  if (company.isPending)
    return (
      <>
        {header}
        <EmptyState tone="loading" title={t('list.loading')} />
      </>
    )
  if (company.isError)
    return (
      <>
        {header}
        <EmptyState tone="error" title={t('company.failedTitle')} text={t('list.failedText')}>
          <Button onClick={() => void company.refetch()}>{t('list.retry')}</Button>
        </EmptyState>
      </>
    )

  const data = company.data
  const reachable = firstOpenStep(data)
  // Reopened wizards start at the first incomplete step; later steps open once the earlier ones are saved.
  const current = Math.min(step ?? reachable, reachable)
  const done = (index: number) => {
    switch (SETUP_STEPS[index]) {
      case 'company':
        return data !== null
      case 'tax':
        return taxProfileComplete(data)
      case 'bank':
        return (data?.bank_accounts ?? []).length > 0
      case 'import':
        return reachable === SETUP_STEPS.length - 1 && index < current
      default:
        return data?.tax?.onboarding_completed === true
    }
  }

  const stored = (saved: Company) => {
    queryClient.setQueryData(['company'], saved)
    void queryClient.invalidateQueries({ queryKey: ['tenant'] })
    void queryClient.invalidateQueries({ queryKey: ['company', 'history'] })
  }
  const goTo = (index: number) => {
    moved.current = true
    setStep(index)
  }
  const saved = (result: Company, advance: boolean) => {
    stored(result)
    // Pin the step: saving may open later steps, which would otherwise move an unpinned wizard ahead.
    if (advance) goTo(current + 1)
    else setStep(current)
  }
  const back = () => goTo(current - 1)
  const next = () => goTo(current + 1)
  const finished = (result: Company) => {
    stored(result)
    void navigate(can('masterdata.read') ? '/more/company' : '/', {
      state: SETUP_COMPLETED_STATE,
    })
  }

  // Remount the step after every save so its draft starts from the stored version. The summary has no inputs; it
  // stays mounted when its logo upload stores a new version.
  const key = `${current}-${data?.version ?? 0}`
  const stepName = SETUP_STEPS[current] ?? 'company'

  return (
    <>
      {header}
      {data?.tax?.onboarding_completed && <Banner>{t('setup.alreadyCompleted')}</Banner>}
      <SetupProgress current={current} reachable={reachable} done={done} onSelect={goTo} />
      <h2 className="setup-step-title" ref={title} tabIndex={-1}>
        {t(`setup.step.${stepName}`)}
      </h2>
      {stepName === 'company' && <CompanyStep key={key} company={data} onSaved={saved} />}
      {stepName === 'tax' && <TaxStep key={key} company={data} onSaved={saved} onBack={back} />}
      {stepName === 'bank' && (
        <BankStep key={key} company={data} onSaved={saved} onBack={back} onSkip={next} />
      )}
      {stepName === 'import' && <ImportStep onBack={back} onNext={next} />}
      {stepName === 'summary' && data !== null && (
        <SummaryStep
          key={current}
          company={data}
          onSaved={finished}
          onBack={back}
          onEdit={goTo}
          onImageChanged={stored}
        />
      )}
      <p className="setup-later">
        <Link to="/" onClick={deferSetup}>
          {t('setup.later')}
        </Link>
      </p>
    </>
  )
}
