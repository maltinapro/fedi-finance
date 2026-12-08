import { useRef, useState, type ReactNode } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import { saveCompany, type Company } from '../../api/masterdata.ts'
import { Banner, Button } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { ErrorSummary } from '../../ui/ErrorSummary.tsx'
import {
  companyDataOfDraft,
  draftOfCompany,
  EMPTY_COMPANY,
  type CompanyDraft,
} from '../masterdata/companyDraft.ts'
import type { FieldsProps } from '../masterdata/companyFields.tsx'
import { issuesOf, useSaveForm } from '../masterdata/formSupport.ts'

interface Props {
  /** The stored company (`null` before the first save); the step edits a draft of it. */
  company: Company | null
  validate?: (draft: CompanyDraft) => Record<string, string>
  /** Changes applied to the draft right before saving (e.g. marking the setup as completed). */
  finalize?: (draft: CompanyDraft) => CompanyDraft
  children: (fields: FieldsProps) => ReactNode
  /** `advance` is false for the "save and stay" button. */
  onSaved: (company: Company, advance: boolean) => void
  onBack?: () => void
  /** Label of the main button; default "Weiter". */
  submitLabel?: string
  /** Offer "save and stay" next to the main button (tax step: refresh the feature preview). */
  stayLabel?: string
  /** Additional actions, e.g. "Überspringen". */
  extra?: ReactNode
}

/**
 * One step of the setup wizard: edits a draft of the whole company and saves the full snapshot with
 * `PUT /api/v1/company` (versioned master data), so fields of other steps are kept as they are.
 * An unchanged draft is not saved again, which avoids empty versions.
 */
export function StepForm({
  company,
  validate = () => ({}),
  finalize = (draft) => draft,
  children,
  onSaved,
  onBack,
  submitLabel,
  stayLabel,
  extra,
}: Props) {
  const { t } = useI18n()
  const api = useApi()
  const [draft, setDraft] = useState<CompanyDraft>(() =>
    company ? draftOfCompany(company) : EMPTY_COMPANY,
  )
  const advance = useRef(true)

  const form = useSaveForm({
    validate: () => validate(draft),
    build: () => companyDataOfDraft(finalize(draft)),
    save: (body) => {
      const unchanged =
        company !== null &&
        JSON.stringify(body) === JSON.stringify(companyDataOfDraft(draftOfCompany(company)))
      return unchanged ? Promise.resolve(company) : saveCompany(api, body)
    },
    onSaved: (saved) => onSaved(saved, advance.current),
  })

  return (
    <form onSubmit={form.submit} noValidate className="setup-step">
      <ErrorSummary issues={issuesOf(form.errors, t)} />
      {form.failure && <Banner tone="error">{form.failure}</Banner>}
      <fieldset className="form-set" disabled={form.pending}>
        {children({ draft, update: setDraft, errors: form.errors })}
      </fieldset>
      <div className="form-actions setup-actions">
        {onBack && (
          <Button variant="text" onClick={onBack} disabled={form.pending}>
            {t('setup.back')}
          </Button>
        )}
        <span className="setup-actions-spacer" />
        {extra}
        {stayLabel && (
          <Button
            type="submit"
            variant="tonal"
            disabled={form.pending}
            onClick={() => {
              advance.current = false
            }}
          >
            {stayLabel}
          </Button>
        )}
        <Button
          type="submit"
          disabled={form.pending}
          onClick={() => {
            advance.current = true
          }}
        >
          {form.pending ? t('action.saving') : (submitLabel ?? t('setup.next'))}
        </Button>
      </div>
    </form>
  )
}
