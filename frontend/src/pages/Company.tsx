import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { Link } from 'react-router'
import { useApi } from '../api/ApiProvider.tsx'
import { companyHistory, fetchCompany } from '../api/masterdata.ts'
import { RequirePermission, useAccess } from '../auth/Access.tsx'
import { Banner, Button, Card, EmptyState, Snackbar } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import type { Company as CompanyVersion } from '../api/masterdata.ts'
import { CompanyForm } from './masterdata/CompanyForm.tsx'
import { CompanyImagesCard } from './masterdata/CompanyImagesCard.tsx'
import { PdfcraftImportCard } from './masterdata/PdfcraftImportCard.tsx'
import { VersionHistory } from './masterdata/VersionHistory.tsx'
import { SetupCompletedSnackbar } from './setup/SetupCompletedSnackbar.tsx'

/** More → Company & appearance (E04-13): company master data with version history. */
export function Company() {
  return (
    <RequirePermission permissions={['masterdata.read']}>
      <CompanyPage />
    </RequirePermission>
  )
}

function CompanyPage() {
  const { t, formatDateTime } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const queryClient = useQueryClient()
  const [notice, setNotice] = useState(false)
  const company = useQuery({
    queryKey: ['company'],
    queryFn: ({ signal }) => fetchCompany(api, signal),
  })
  const readOnly = !can('settings.manage')
  // Image uploads create company versions too, but must not reset unsaved input in the form (keyed by version).
  const [imageVersion, setImageVersion] = useState<{ version: number; key: number } | null>(null)
  const currentVersion = company.data?.version ?? 0
  const formKey = imageVersion?.version === currentVersion ? imageVersion.key : currentVersion
  const imageChanged = (saved: CompanyVersion) => {
    setImageVersion({ version: saved.version, key: formKey })
    queryClient.setQueryData(['company'], saved)
    void queryClient.invalidateQueries({ queryKey: ['tenant'] })
    void queryClient.invalidateQueries({ queryKey: ['company', 'history'] })
  }

  return (
    <>
      <h1>{t('more.company')}</h1>
      {company.isPending ? (
        <EmptyState tone="loading" title={t('list.loading')} />
      ) : company.isError ? (
        <EmptyState tone="error" title={t('company.failedTitle')} text={t('list.failedText')}>
          <Button onClick={() => void company.refetch()}>{t('list.retry')}</Button>
        </EmptyState>
      ) : (
        <>
          {company.data === null ? (
            <Banner>{t('company.notConfigured')}</Banner>
          ) : (
            <p className="form-meta">
              {t('company.version', {
                version: company.data.version,
                since: formatDateTime(company.data.valid_from),
                by: company.data.changed_by,
              })}
            </p>
          )}
          {readOnly && <Banner>{t('company.readOnly')}</Banner>}
          {(company.data === null || !company.data.tax?.onboarding_completed) && (
            <Card heading={t('company.setup.title')}>
              {readOnly ? (
                <p>{t('company.setup.readOnly')}</p>
              ) : (
                <>
                  <p>{t('company.setup.text')}</p>
                  <Link className="ui-button ui-button-filled" to="/setup">
                    {t('setup.start')}
                  </Link>
                </>
              )}
            </Card>
          )}
          <CompanyForm
            key={formKey}
            company={company.data}
            readOnly={readOnly}
            onSaved={() => {
              void queryClient.invalidateQueries({ queryKey: ['company'] })
              void queryClient.invalidateQueries({ queryKey: ['tenant'] })
              setNotice(true)
            }}
          />
          <CompanyImagesCard company={company.data} onChanged={imageChanged} />
          {can('masterdata.write') && <PdfcraftImportCard />}
          {company.data !== null && (
            <section>
              <h2>{t('company.history')}</h2>
              <VersionHistory
                queryKey={['company', 'history', company.data.version]}
                fetchHistory={(signal) => companyHistory(api, signal)}
                caption={t('company.history')}
                summary={{ header: t('history.name'), cell: (version) => version.name }}
              />
            </section>
          )}
        </>
      )}
      <Snackbar open={notice} onClose={() => setNotice(false)}>
        {t('form.saved')}
      </Snackbar>
      <SetupCompletedSnackbar />
    </>
  )
}
