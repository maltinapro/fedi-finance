import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import {
  saveCompany,
  type ChartOfAccounts,
  type Company,
  type LegalForm,
  type TaxMode,
  type VatPeriod,
  type Visibility,
} from '../../api/masterdata.ts'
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
  EMPTY_BANK,
  EMPTY_COMPANY,
  LEGAL_FORMS,
  type BankDraft,
  CHARTS_OF_ACCOUNTS,
  TAX_MODES,
  VAT_PERIODS,
  VISIBILITIES,
  VISIBILITY_FIELDS,
  type CompanyDraft,
  type VisibilityField,
} from './companyDraft.ts'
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
  const setBank = (index: number, key: keyof BankDraft, value: string) =>
    setDraft((current) => ({
      ...current,
      bankAccounts: current.bankAccounts.map((bank, i) =>
        i === index ? { ...bank, [key]: value } : bank,
      ),
    }))
  const setVisibility = (field: VisibilityField, value: Visibility) =>
    setDraft((current) => ({
      ...current,
      visibility: { ...current.visibility, [field]: value },
    }))
  const setDirector = (index: number, value: string) =>
    setDraft((current) => ({
      ...current,
      managingDirectors: current.managingDirectors.map((name, i) => (i === index ? value : name)),
    }))

  const form = useSaveForm({
    validate: () => {
      const errors: Record<string, string> = {}
      if (draft.name.trim() === '') errors.name = t('form.requiredError')
      if (draft.country.trim() === '') errors['address.country'] = t('form.requiredError')
      if (draft.currency.trim() === '') errors.currency = t('form.requiredError')
      draft.managingDirectors.forEach((name, index) => {
        if (name.trim() === '') errors[`managing_directors[${index}]`] = t('form.requiredError')
      })
      draft.bankAccounts.forEach((bank, index) => {
        if (bank.iban.trim() === '')
          errors[`bank_accounts[${index}].iban`] = t('form.requiredError')
      })
      return errors
    },
    build: () => companyDataOfDraft(draft),
    save: (body) => saveCompany(api, body),
    onSaved,
  })
  const { errors } = form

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
            <TextField
              label={t('field.name')}
              name="name"
              required
              value={draft.name}
              error={errors.name}
              onChange={(e) => set('name', e.target.value)}
            />
            <SelectField
              label={t('field.legalForm')}
              name="legal_form"
              options={LEGAL_FORMS.map((value) => ({ value, label: t(`legalForm.${value}`) }))}
              value={draft.legalForm}
              error={errors.legal_form}
              onChange={(value) => set('legalForm', value as LegalForm)}
            />
          </div>
        </Card>
        <Card heading={t('company.section.address')}>
          <div className="form-grid">
            <TextField
              label={t('field.street')}
              name="address.street"
              value={draft.street}
              error={errors['address.street']}
              onChange={(e) => set('street', e.target.value)}
            />
            <TextField
              label={t('field.postalCode')}
              name="address.postal_code"
              value={draft.postalCode}
              error={errors['address.postal_code']}
              onChange={(e) => set('postalCode', e.target.value)}
            />
            <TextField
              label={t('field.city')}
              name="address.city"
              value={draft.city}
              error={errors['address.city']}
              onChange={(e) => set('city', e.target.value)}
            />
            <TextField
              label={t('field.country')}
              name="address.country"
              required
              maxLength={2}
              value={draft.country}
              error={errors['address.country']}
              onChange={(e) => set('country', e.target.value.toUpperCase())}
            />
          </div>
        </Card>
        <Card heading={t('company.section.contact')}>
          <div className="form-grid">
            <TextField
              label={t('field.email')}
              name="email"
              type="email"
              value={draft.email}
              error={errors.email}
              onChange={(e) => set('email', e.target.value)}
            />
            <TextField
              label={t('field.phone')}
              name="phone"
              type="tel"
              value={draft.phone}
              error={errors.phone}
              onChange={(e) => set('phone', e.target.value)}
            />
            <TextField
              label={t('field.website')}
              name="website"
              type="url"
              value={draft.website}
              error={errors.website}
              onChange={(e) => set('website', e.target.value)}
            />
          </div>
        </Card>
        <Card heading={t('company.section.tax')}>
          <div className="form-grid">
            <TextField
              label={t('field.vatId')}
              name="vat_id"
              value={draft.vatId}
              error={errors.vat_id}
              onChange={(e) => set('vatId', e.target.value)}
            />
            <TextField
              label={t('field.taxNumber')}
              name="tax_number"
              value={draft.taxNumber}
              error={errors.tax_number}
              onChange={(e) => set('taxNumber', e.target.value)}
            />
            <TextField
              label={t('field.registerCourt')}
              name="register_court"
              value={draft.registerCourt}
              error={errors.register_court}
              onChange={(e) => set('registerCourt', e.target.value)}
            />
            <TextField
              label={t('field.registerNumber')}
              name="register_number"
              value={draft.registerNumber}
              error={errors.register_number}
              onChange={(e) => set('registerNumber', e.target.value)}
            />
          </div>
        </Card>
        <Card heading={t('company.section.taxProfile')}>
          <p className="field-hint">{t('company.taxProfileHint')}</p>
          <div className="form-grid">
            <SelectField
              label={t('field.taxMode')}
              name="tax.tax_mode"
              options={TAX_MODES.map((value) => ({ value, label: t(`taxMode.${value}`) }))}
              value={draft.taxMode}
              error={errors['tax.tax_mode']}
              onChange={(value) => set('taxMode', value as TaxMode)}
            />
            <SelectField
              label={t('field.chartOfAccounts')}
              name="tax.chart_of_accounts"
              placeholder={t('chart.none')}
              options={CHARTS_OF_ACCOUNTS.map((value) => ({ value, label: t(`chart.${value}`) }))}
              value={draft.chartOfAccounts}
              error={errors['tax.chart_of_accounts']}
              onChange={(value) => set('chartOfAccounts', value as ChartOfAccounts | '')}
            />
            {draft.taxMode === 'regular' && (
              <SelectField
                label={t('field.vatPeriod')}
                name="tax.vat_period"
                placeholder={t('vatPeriod.none')}
                options={VAT_PERIODS.map((value) => ({ value, label: t(`vatPeriod.${value}`) }))}
                value={draft.vatPeriod}
                error={errors['tax.vat_period']}
                onChange={(value) => set('vatPeriod', value as VatPeriod | '')}
              />
            )}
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
          {draft.managingDirectors.map((name, index) => {
            const label = t('field.managingDirector', { n: index + 1 })
            return (
              <div className="form-item form-item-inline" key={index}>
                <TextField
                  label={label}
                  name={`managing_directors[${index}]`}
                  value={name}
                  error={errors[`managing_directors[${index}]`]}
                  onChange={(e) => setDirector(index, e.target.value)}
                />
                <Button
                  variant="text"
                  label={t('action.removeItem', { item: label })}
                  onClick={() =>
                    setDraft((current) => ({
                      ...current,
                      managingDirectors: current.managingDirectors.filter((_, i) => i !== index),
                    }))
                  }
                >
                  {t('action.remove')}
                </Button>
              </div>
            )
          })}
          <Button
            variant="tonal"
            onClick={() =>
              setDraft((c) => ({ ...c, managingDirectors: [...c.managingDirectors, ''] }))
            }
          >
            {t('company.addDirector')}
          </Button>
        </Card>
        <Card heading={t('company.section.banks')}>
          {draft.bankAccounts.map((bank, index) => {
            const label = t('field.bankAccount', { n: index + 1 })
            const path = `bank_accounts[${index}]`
            return (
              <fieldset className="form-item" key={index}>
                <legend>{label}</legend>
                <div className="form-grid">
                  <TextField
                    label={t('field.iban')}
                    name={`${path}.iban`}
                    required
                    value={bank.iban}
                    error={errors[`${path}.iban`]}
                    onChange={(e) => setBank(index, 'iban', e.target.value)}
                  />
                  <TextField
                    label={t('field.bic')}
                    name={`${path}.bic`}
                    value={bank.bic}
                    error={errors[`${path}.bic`]}
                    onChange={(e) => setBank(index, 'bic', e.target.value)}
                  />
                  <TextField
                    label={t('field.accountHolder')}
                    name={`${path}.account_holder`}
                    value={bank.accountHolder}
                    error={errors[`${path}.account_holder`]}
                    onChange={(e) => setBank(index, 'accountHolder', e.target.value)}
                  />
                  <TextField
                    label={t('field.bankName')}
                    name={`${path}.bank_name`}
                    value={bank.bankName}
                    error={errors[`${path}.bank_name`]}
                    onChange={(e) => setBank(index, 'bankName', e.target.value)}
                  />
                </div>
                <Button
                  variant="text"
                  label={t('action.removeItem', { item: label })}
                  onClick={() =>
                    setDraft((current) => ({
                      ...current,
                      bankAccounts: current.bankAccounts.filter((_, i) => i !== index),
                    }))
                  }
                >
                  {t('action.remove')}
                </Button>
              </fieldset>
            )
          })}
          <Button
            variant="tonal"
            onClick={() =>
              setDraft((c) => ({ ...c, bankAccounts: [...c.bankAccounts, EMPTY_BANK] }))
            }
          >
            {t('company.addBank')}
          </Button>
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

/** The read-only features the backend derives from the legal form and the tax profile. */
function FeatureList({ company }: { company: Company | null }) {
  const { t } = useI18n()
  const yesNo = (value: boolean) => t(value ? 'features.yes' : 'features.no')
  return (
    <div className="feature-list">
      <h3>{t('company.section.features')}</h3>
      {company ? (
        <dl>
          <dt>{t('features.bookkeeping')}</dt>
          <dd>{t(`features.bookkeeping.${company.features.bookkeeping}`)}</dd>
          <dt>{t('features.chargesVat')}</dt>
          <dd>{yesNo(company.features.charges_vat)}</dd>
          <dt>{t('features.smallBusinessNote')}</dt>
          <dd>{yesNo(company.features.small_business_note)}</dd>
          <dt>{t('features.registerDetails')}</dt>
          <dd>{yesNo(company.features.register_details)}</dd>
        </dl>
      ) : (
        <p className="field-hint">{t('company.featuresNone')}</p>
      )}
      <p className="field-hint">{t('company.featuresHint')}</p>
    </div>
  )
}
