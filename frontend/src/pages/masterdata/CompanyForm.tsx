import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import { saveCompany, type Company, type Visibility } from '../../api/masterdata.ts'
import { Banner, Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { ErrorSummary } from '../../ui/ErrorSummary.tsx'
import { CheckboxField } from '../../ui/CheckboxField.tsx'
import { SelectField } from '../../ui/SelectField.tsx'
import { TextAreaField } from '../../ui/TextAreaField.tsx'
import { TextField } from '../../ui/TextField.tsx'
import {
  companyDataOfDraft,
  draftOfCompany,
  EMPTY_COMPANY,
  VISIBILITIES,
  VISIBILITY_FIELDS,
  type CompanyDraft,
  type VisibilityField,
} from './companyDraft.ts'
import {
  AddressFields,
  BankFields,
  BasicsFields,
  ContactFields,
  DirectorsFields,
  FeatureList,
  RegisterFields,
  requiredErrors,
  TaxIdFields,
  TaxProfileFields,
} from './companyFields.tsx'
import { issuesOf, useSaveForm } from './formSupport.ts'

interface Props {
  /** The stored company, or `null` while it is not configured yet. */
  company: Company | null
  readOnly: boolean
  onSaved: () => void
}

/** Form of the company data and the appearance of its documents (`PUT /api/v1/company`). */
export function CompanyForm({ company, readOnly, onSaved }: Props) {
  const { t, locale } = useI18n()
  const api = useApi()
  const [draft, setDraft] = useState<CompanyDraft>(() =>
    company ? draftOfCompany(company) : EMPTY_COMPANY,
  )
  const set = <K extends keyof CompanyDraft>(key: K, value: CompanyDraft[K]) =>
    setDraft((current) => ({ ...current, [key]: value }))
  const setVisibility = (field: VisibilityField, value: Visibility) =>
    setDraft((current) => ({
      ...current,
      visibility: { ...current.visibility, [field]: value },
    }))

  const form = useSaveForm({
    validate: () =>
      requiredErrors(draft, t('form.requiredError'), {
        basics: true,
        currency: true,
        directors: true,
        banks: true,
      }),
    build: () => companyDataOfDraft(draft),
    save: (body) => saveCompany(api, body),
    onSaved,
  })
  const { errors } = form
  const fields = { draft, update: setDraft, errors }

  const months = Array.from({ length: 12 }, (_, index) => ({
    value: String(index + 1),
    label: new Intl.DateTimeFormat(locale, { month: 'long' }).format(new Date(2000, index, 1)),
  }))

  return (
    <form onSubmit={form.submit} noValidate>
      <ErrorSummary issues={issuesOf(errors, t)} />
      {form.failure && <Banner tone="error">{form.failure}</Banner>}
      <fieldset className="form-set" disabled={readOnly || form.pending}>
        <Card heading={t('company.section.basics')}>
          <div className="form-grid">
            <BasicsFields {...fields} />
          </div>
        </Card>
        <Card heading={t('company.section.address')}>
          <div className="form-grid">
            <AddressFields {...fields} />
          </div>
        </Card>
        <Card heading={t('company.section.contact')}>
          <div className="form-grid">
            <ContactFields {...fields} />
          </div>
        </Card>
        <Card heading={t('company.section.tax')}>
          <div className="form-grid">
            <TaxIdFields {...fields} />
            <RegisterFields {...fields} />
          </div>
        </Card>
        <Card heading={t('company.section.taxProfile')}>
          <p className="field-hint">{t('company.taxProfileHint')}</p>
          <div className="form-grid">
            <TaxProfileFields {...fields} />
            <CheckboxField
              label={t('field.onboardingCompleted')}
              name="tax.onboarding_completed"
              checked={draft.onboardingCompleted}
              error={errors['tax.onboarding_completed']}
              onChange={(checked) => set('onboardingCompleted', checked)}
            />
          </div>
          <FeatureList company={company} />
        </Card>
        <Card heading={t('company.section.directors')}>
          <DirectorsFields {...fields} />
        </Card>
        <Card heading={t('company.section.banks')}>
          <BankFields {...fields} />
        </Card>
        <Card heading={t('company.section.visibility')}>
          <p className="field-hint">{t('company.visibilityHint')}</p>
          <div className="form-grid">
            {VISIBILITY_FIELDS.map((field) => (
              <SelectField
                key={field}
                label={t(`visibility.field.${field}`)}
                name={`visibility.${field}`}
                options={VISIBILITIES.map((value) => ({ value, label: t(`visibility.${value}`) }))}
                value={draft.visibility[field]}
                error={errors[`visibility.${field}`]}
                onChange={(value) => setVisibility(field, value as Visibility)}
              />
            ))}
          </div>
        </Card>
        <Card heading={t('company.section.fiscal')}>
          <div className="form-grid">
            <SelectField
              label={t('field.fiscalYearStartMonth')}
              name="fiscal_year_start_month"
              options={months}
              value={String(draft.fiscalYearStartMonth)}
              error={errors.fiscal_year_start_month}
              onChange={(value) => set('fiscalYearStartMonth', Number(value))}
            />
            <TextField
              label={t('field.currency')}
              name="currency"
              required
              maxLength={3}
              value={draft.currency}
              error={errors.currency}
              onChange={(e) => set('currency', e.target.value.toUpperCase())}
            />
          </div>
        </Card>
        <Card heading={t('company.section.appearance')}>
          <div className="form-grid">
            <TextField
              label={t('field.accentColor')}
              name="appearance.accent_color"
              hint={t('company.accentHint')}
              value={draft.accentColor}
              error={errors['appearance.accent_color']}
              onChange={(e) => set('accentColor', e.target.value)}
            />
            <TextField
              label={t('field.font')}
              name="appearance.font"
              value={draft.font}
              error={errors['appearance.font']}
              onChange={(e) => set('font', e.target.value)}
            />
            <TextField
              label={t('field.design')}
              name="appearance.design"
              value={draft.design}
              error={errors['appearance.design']}
              onChange={(e) => set('design', e.target.value)}
            />
          </div>
          <TextAreaField
            label={t('field.introText')}
            name="appearance.intro_text"
            value={draft.introText}
            error={errors['appearance.intro_text']}
            onChange={(e) => set('introText', e.target.value)}
          />
          <TextAreaField
            label={t('field.closingText')}
            name="appearance.closing_text"
            value={draft.closingText}
            error={errors['appearance.closing_text']}
            onChange={(e) => set('closingText', e.target.value)}
          />
          <TextAreaField
            label={t('field.footerText')}
            name="appearance.footer_text"
            value={draft.footerText}
            error={errors['appearance.footer_text']}
            onChange={(e) => set('footerText', e.target.value)}
          />
        </Card>
      </fieldset>
      {!readOnly && (
        <div className="form-actions">
          <Button type="submit" disabled={form.pending}>
            {t(form.pending ? 'action.saving' : 'action.save')}
          </Button>
        </div>
      )}
    </form>
  )
}
