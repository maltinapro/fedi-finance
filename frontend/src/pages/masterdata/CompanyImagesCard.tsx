import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import { ApiError } from '../../api/errors.ts'
import {
  deleteCompanyImage,
  fetchSignature,
  fetchTenantLogo,
  imageFileProblem,
  uploadCompanyImage,
  type ImageKind,
} from '../../api/images.ts'
import type { Company } from '../../api/masterdata.ts'
import { useAccess } from '../../auth/Access.tsx'
import { Banner, Button, Card, Snackbar } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { BlobImage } from '../../ui/BlobImage.tsx'
import { FileField } from '../../ui/FileField.tsx'
import { describeError } from './formSupport.ts'

interface Props {
  /** The stored company; uploads need it (the API answers 404 before the company is configured). */
  company: Company | null
  /** Which images to offer (the setup wizard only offers the logo). */
  kinds?: readonly ImageKind[]
  /** Every upload or removal creates a new company version, which is handed over here. */
  onChanged: (company: Company) => void
}

/** Logo and signature image of the company (E04-13): preview, upload (PNG/JPEG, at most 1 MiB) and removal. */
export function CompanyImagesCard({ company, kinds = ['logo', 'signature'], onChanged }: Props) {
  const { t } = useI18n()
  const [notice, setNotice] = useState<string | null>(null)
  return (
    <Card heading={t(kinds.length > 1 ? 'images.title' : 'images.logo')}>
      <p className="field-hint">{t(kinds.length > 1 ? 'images.text' : 'images.logoText')}</p>
      {company === null && <Banner>{t('images.noCompany')}</Banner>}
      <div className="image-slots">
        {kinds.map((kind) => (
          <ImageSlot
            key={kind}
            kind={kind}
            company={company}
            onChanged={(saved, message) => {
              onChanged(saved)
              setNotice(message)
            }}
          />
        ))}
      </div>
      <Snackbar open={notice !== null} onClose={() => setNotice(null)}>
        {notice}
      </Snackbar>
    </Card>
  )
}

type Translate = ReturnType<typeof useI18n>['t']

/** Message for a failed upload or removal; 503 means the operator has not configured the file storage. */
function imageErrorMessage(error: unknown, t: Translate): string {
  if (error instanceof ApiError) {
    if (error.status === 503) return t('images.storageMissing')
    if (error.status === 413) return t('images.tooLarge')
    if (error.status === 422) return t('images.wrongType')
    if (error.status === 404) return t('images.noCompany')
  }
  return describeError(error, t)
}

function ImageSlot({
  kind,
  company,
  onChanged,
}: {
  kind: ImageKind
  company: Company | null
  onChanged: (company: Company, message: string) => void
}) {
  const { t, formatNumber } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const [problem, setProblem] = useState<string | null>(null)
  const [failure, setFailure] = useState<string | null>(null)
  // A new key clears the file input, so the same file can be chosen again.
  const [inputKey, setInputKey] = useState(0)
  const stored = company?.appearance?.[kind] ?? null
  const sha = stored?.sha256 ?? null

  const preview = useQuery({
    queryKey: ['company-image', kind, sha],
    queryFn: ({ signal }) =>
      kind === 'logo'
        ? fetchTenantLogo(api, `/api/v1/tenant/logo?v=${sha}`, signal)
        : fetchSignature(api, signal),
    enabled: sha !== null,
    staleTime: Infinity,
    retry: false,
  })
  const blob = sha ? preview.data : undefined

  const mutation = useMutation({
    mutationFn: (file: File | null) =>
      file ? uploadCompanyImage(api, kind, file) : deleteCompanyImage(api, kind),
  })
  const run = (file: File | null) => {
    setFailure(null)
    mutation.mutate(file, {
      onSuccess: (saved) =>
        onChanged(saved, t(file ? `images.${kind}.uploaded` : `images.${kind}.removed`)),
      onError: (error) => setFailure(imageErrorMessage(error, t)),
      onSettled: () => setInputKey((key) => key + 1),
    })
  }
  const choose = (file: File | null) => {
    setProblem(null)
    setFailure(null)
    if (!file) return
    const check = imageFileProblem(file)
    if (check) {
      setProblem(t(check === 'type' ? 'images.wrongType' : 'images.tooLarge'))
      return
    }
    run(file)
  }

  const allowed = can('settings.manage') && company !== null && !mutation.isPending
  return (
    <section className="image-slot" aria-labelledby={`image-${kind}-title`}>
      <h3 id={`image-${kind}-title`}>{t(`images.${kind}`)}</h3>
      <div className="image-preview">
        {stored === null ? (
          <p className="field-hint">{t(`images.${kind}.none`)}</p>
        ) : blob ? (
          <BlobImage blob={blob} alt={t(`images.${kind}.preview`)} />
        ) : preview.isError ? (
          <p className="field-hint">
            {preview.error instanceof ApiError && preview.error.status === 503
              ? t('images.storageMissing')
              : t('images.previewFailed')}
          </p>
        ) : (
          <p className="field-hint">{t('list.loading')}</p>
        )}
      </div>
      {stored && (
        <p className="field-hint">
          {t('images.meta', {
            type: stored.media_type === 'image/png' ? 'PNG' : 'JPEG',
            size: formatNumber(Math.max(1, Math.round(stored.size / 1024))),
          })}
        </p>
      )}
      <FileField
        key={inputKey}
        label={t(`images.${kind}.upload`)}
        name={`appearance.${kind}`}
        accept="image/png,image/jpeg"
        disabled={!allowed}
        error={problem ?? undefined}
        onFile={choose}
      />
      <p className="field-hint">{t('images.limits')}</p>
      {failure && <Banner tone="error">{failure}</Banner>}
      <div className="form-actions">
        <Button variant="text" disabled={!allowed || stored === null} onClick={() => run(null)}>
          {t(mutation.isPending ? 'images.working' : `images.${kind}.remove`)}
        </Button>
      </div>
    </section>
  )
}
