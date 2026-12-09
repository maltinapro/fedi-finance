import type {
  ChartOfAccounts,
  Company,
  LegalForm,
  TaxMode,
  VatPeriod,
} from '../../api/masterdata.ts'
import { useId, type ReactNode } from 'react'
import { AppIcon, Button } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { SelectField } from '../../ui/SelectField.tsx'
import { TextField } from '../../ui/TextField.tsx'
import {
  CHARTS_OF_ACCOUNTS,
  EMPTY_BANK,
  LEGAL_FORMS,
  TAX_MODES,
  VAT_PERIODS,
  type BankDraft,
  type CompanyDraft,
} from './companyDraft.ts'

/** Field groups of the company data, shared by the company form (E04-13) and the setup wizard (E04-02). */
export interface FieldsProps {
  draft: CompanyDraft
  update: (change: (draft: CompanyDraft) => CompanyDraft) => void
  errors: Record<string, string>
}

const setter =
  (update: FieldsProps['update']) =>
  <K extends keyof CompanyDraft>(key: K, value: CompanyDraft[K]) =>
    update((current) => ({ ...current, [key]: value }))

/** Name and legal form (fields only; the caller provides the grid). */
export function BasicsFields({ draft, update, errors }: FieldsProps) {
  const { t } = useI18n()
  const set = setter(update)
  return (
    <>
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
    </>
  )
}

export function AddressFields({ draft, update, errors }: FieldsProps) {
  const { t } = useI18n()
  const set = setter(update)
  return (
    <>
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
    </>
  )
}

export function ContactFields({ draft, update, errors }: FieldsProps) {
  const { t } = useI18n()
  const set = setter(update)
  return (
    <>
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
    </>
  )
}

/** VAT ID and tax number. */
export function TaxIdFields({ draft, update, errors }: FieldsProps) {
  const { t } = useI18n()
  const set = setter(update)
  return (
    <>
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
    </>
  )
}

/** Register court and number. */
export function RegisterFields({ draft, update, errors }: FieldsProps) {
  const { t } = useI18n()
  const set = setter(update)
  return (
    <>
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
    </>
  )
}

/** Taxation, chart of accounts and (for regular taxation only) the VAT return period. */
export function TaxProfileFields({
  draft,
  update,
  errors,
  required = false,
}: FieldsProps & { required?: boolean }) {
  const { t } = useI18n()
  const set = setter(update)
  return (
    <>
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
        required={required}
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
          required={required}
          placeholder={t('vatPeriod.none')}
          options={VAT_PERIODS.map((value) => ({ value, label: t(`vatPeriod.${value}`) }))}
          value={draft.vatPeriod}
          error={errors['tax.vat_period']}
          onChange={(value) => set('vatPeriod', value as VatPeriod | '')}
        />
      )}
    </>
  )
}

/** The list of managing directors with add/remove buttons. */
export function DirectorsFields({ draft, update, errors }: FieldsProps) {
  const { t } = useI18n()
  return (
    <>
      {draft.managingDirectors.map((name, index) => {
        const label = t('field.managingDirector', { n: index + 1 })
        return (
          <div className="form-item form-item-inline" key={index}>
            <TextField
              label={label}
              name={`managing_directors[${index}]`}
              value={name}
              error={errors[`managing_directors[${index}]`]}
              onChange={(e) =>
                update((current) => ({
                  ...current,
                  managingDirectors: current.managingDirectors.map((value, i) =>
                    i === index ? e.target.value : value,
                  ),
                }))
              }
            />
            <Button
              variant="text"
              label={t('action.removeItem', { item: label })}
              onClick={() =>
                update((current) => ({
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
        onClick={() => update((c) => ({ ...c, managingDirectors: [...c.managingDirectors, ''] }))}
      >
        {t('company.addDirector')}
      </Button>
    </>
  )
}

/** The list of bank accounts with add/remove buttons. */
export function BankFields({ draft, update, errors }: FieldsProps) {
  const { t } = useI18n()
  const setBank = (index: number, key: keyof BankDraft, value: string) =>
    update((current) => ({
      ...current,
      bankAccounts: current.bankAccounts.map((bank, i) =>
        i === index ? { ...bank, [key]: value } : bank,
      ),
    }))
  return (
    <>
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
                update((current) => ({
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
        onClick={() => update((c) => ({ ...c, bankAccounts: [...c.bankAccounts, EMPTY_BANK] }))}
      >
        {t('company.addBank')}
      </Button>
    </>
  )
}

/** Client-side checks shared by the company form and the wizard: field path to message. */
export function requiredErrors(
  draft: CompanyDraft,
  message: string,
  parts: { basics?: boolean; directors?: boolean; banks?: boolean; currency?: boolean },
): Record<string, string> {
  const errors: Record<string, string> = {}
  if (parts.basics) {
    if (draft.name.trim() === '') errors.name = message
    if (draft.country.trim() === '') errors['address.country'] = message
  }
  if (parts.currency && draft.currency.trim() === '') errors.currency = message
  if (parts.directors) {
    draft.managingDirectors.forEach((name, index) => {
      if (name.trim() === '') errors[`managing_directors[${index}]`] = message
    })
  }
  if (parts.banks) {
    draft.bankAccounts.forEach((bank, index) => {
      if (bank.iban.trim() === '') errors[`bank_accounts[${index}].iban`] = message
    })
  }
  return errors
}

/** The read-only features the backend derives from the legal form and the tax profile, as a two-column table. */
export function FeatureList({ company }: { company: Company | null }) {
  const { t } = useI18n()
  const headingId = useId()
  const flag = (value: boolean) => (
    <span className={`feature-flag feature-flag-${value ? 'yes' : 'no'}`}>
      <AppIcon name={value ? 'check' : 'close'} size={16} />
      {t(value ? 'features.yes' : 'features.no')}
    </span>
  )
  const rows: [string, ReactNode][] = company
    ? [
        [t('features.bookkeeping'), t(`features.bookkeeping.${company.features.bookkeeping}`)],
        [t('features.chargesVat'), flag(company.features.charges_vat)],
        [t('features.smallBusinessNote'), flag(company.features.small_business_note)],
        [t('features.registerDetails'), flag(company.features.register_details)],
      ]
    : []
  return (
    <div className="feature-list">
      <h3 id={headingId}>{t('company.section.features')}</h3>
      {company ? (
        <table aria-labelledby={headingId}>
          <thead className="sr-only">
            <tr>
              <th scope="col">{t('features.feature')}</th>
              <th scope="col">{t('features.value')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(([label, value]) => (
              <tr key={label}>
                <th scope="row">{label}</th>
                <td>{value}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        <p className="field-hint">{t('company.featuresNone')}</p>
      )}
      <p className="field-hint">{t('company.featuresHint')}</p>
    </div>
  )
}
