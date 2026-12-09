import type {
  BankAccount,
  ChartOfAccounts,
  Company,
  CompanyData,
  FieldVisibility,
  LegalForm,
  TaxMode,
  VatPeriod,
  Visibility,
} from '../../api/masterdata.ts'
import { textOrNull } from './formSupport.ts'

export const LEGAL_FORMS: readonly LegalForm[] = [
  'sole_proprietor',
  'freelancer',
  'gbr',
  'ohg',
  'kg',
  'ug',
  'gmbh',
  'ev',
]

export const TAX_MODES: readonly TaxMode[] = ['regular', 'small_business']
export const CHARTS_OF_ACCOUNTS: readonly ChartOfAccounts[] = ['skr03', 'skr04']
export const VAT_PERIODS: readonly VatPeriod[] = ['monthly', 'quarterly', 'yearly']
export const VISIBILITIES: readonly Visibility[] = ['private', 'partner', 'public']

/** The field groups whose release for the federation is decided per company (E04-06). */
export const VISIBILITY_FIELDS = [
  'address',
  'email',
  'phone',
  'website',
  'vat_id',
  'tax_number',
  'register',
  'managing_directors',
  'bank_accounts',
] as const satisfies readonly (keyof FieldVisibility)[]

export type VisibilityField = (typeof VISIBILITY_FIELDS)[number]

export interface BankDraft {
  iban: string
  bic: string
  accountHolder: string
  bankName: string
}

export interface CompanyDraft {
  name: string
  legalForm: LegalForm
  street: string
  postalCode: string
  city: string
  country: string
  email: string
  phone: string
  website: string
  vatId: string
  taxNumber: string
  registerCourt: string
  registerNumber: string
  managingDirectors: string[]
  bankAccounts: BankDraft[]
  taxMode: TaxMode
  chartOfAccounts: ChartOfAccounts | ''
  vatPeriod: VatPeriod | ''
  onboardingCompleted: boolean
  visibility: Record<VisibilityField, Visibility>
  fiscalYearStartMonth: number
  currency: string
  design: string
  accentColor: string
  font: string
  introText: string
  closingText: string
  footerText: string
}

const PRIVATE_VISIBILITY = Object.fromEntries(
  VISIBILITY_FIELDS.map((field) => [field, 'private']),
) as Record<VisibilityField, Visibility>

export const EMPTY_BANK: BankDraft = { iban: '', bic: '', accountHolder: '', bankName: '' }

/** Defaults of a company that is not configured yet. */
export const EMPTY_COMPANY: CompanyDraft = {
  name: '',
  legalForm: 'gmbh',
  street: '',
  postalCode: '',
  city: '',
  country: 'DE',
  email: '',
  phone: '',
  website: '',
  vatId: '',
  taxNumber: '',
  registerCourt: '',
  registerNumber: '',
  managingDirectors: [],
  bankAccounts: [],
  taxMode: 'regular',
  chartOfAccounts: '',
  vatPeriod: '',
  onboardingCompleted: false,
  visibility: PRIVATE_VISIBILITY,
  fiscalYearStartMonth: 1,
  currency: 'EUR',
  design: '',
  accentColor: '',
  font: '',
  introText: '',
  closingText: '',
  footerText: '',
}

export function draftOfCompany(company: Company): CompanyDraft {
  const appearance = company.appearance ?? {}
  const tax = company.tax ?? {}
  const visibility = company.visibility ?? {}
  return {
    name: company.name,
    legalForm: company.legal_form,
    street: company.address.street ?? '',
    postalCode: company.address.postal_code ?? '',
    city: company.address.city ?? '',
    country: company.address.country,
    email: company.email ?? '',
    phone: company.phone ?? '',
    website: company.website ?? '',
    vatId: company.vat_id ?? '',
    taxNumber: company.tax_number ?? '',
    registerCourt: company.register_court ?? '',
    registerNumber: company.register_number ?? '',
    managingDirectors: company.managing_directors ?? [],
    bankAccounts: (company.bank_accounts ?? []).map((bank: BankAccount) => ({
      iban: bank.iban,
      bic: bank.bic ?? '',
      accountHolder: bank.account_holder ?? '',
      bankName: bank.bank_name ?? '',
    })),
    taxMode: tax.tax_mode ?? 'regular',
    chartOfAccounts: tax.chart_of_accounts ?? '',
    vatPeriod: tax.vat_period ?? '',
    onboardingCompleted: tax.onboarding_completed ?? false,
    visibility: Object.fromEntries(
      VISIBILITY_FIELDS.map((field) => [field, visibility[field] ?? 'private']),
    ) as Record<VisibilityField, Visibility>,
    fiscalYearStartMonth: company.fiscal_year_start_month,
    currency: company.currency,
    design: appearance.design ?? '',
    accentColor: appearance.accent_color ?? '',
    font: appearance.font ?? '',
    introText: appearance.intro_text ?? '',
    closingText: appearance.closing_text ?? '',
    footerText: appearance.footer_text ?? '',
  }
}

export function companyDataOfDraft(draft: CompanyDraft): CompanyData {
  return {
    name: draft.name.trim(),
    legal_form: draft.legalForm,
    address: {
      street: textOrNull(draft.street),
      postal_code: textOrNull(draft.postalCode),
      city: textOrNull(draft.city),
      country: draft.country.trim().toUpperCase(),
    },
    email: textOrNull(draft.email),
    phone: textOrNull(draft.phone),
    website: textOrNull(draft.website),
    vat_id: textOrNull(draft.vatId),
    tax_number: textOrNull(draft.taxNumber),
    register_court: textOrNull(draft.registerCourt),
    register_number: textOrNull(draft.registerNumber),
    managing_directors: draft.managingDirectors.map((name) => name.trim()),
    bank_accounts: draft.bankAccounts.map((bank) => ({
      iban: bank.iban.trim(),
      bic: textOrNull(bank.bic),
      account_holder: textOrNull(bank.accountHolder),
      bank_name: textOrNull(bank.bankName),
    })),
    tax: {
      tax_mode: draft.taxMode,
      chart_of_accounts: draft.chartOfAccounts || null,
      // The filing period only exists for regular taxation.
      vat_period: draft.taxMode === 'regular' ? draft.vatPeriod || null : null,
      onboarding_completed: draft.onboardingCompleted,
    },
    visibility: { ...draft.visibility },
    fiscal_year_start_month: draft.fiscalYearStartMonth,
    currency: draft.currency.trim().toUpperCase(),
    appearance: {
      design: textOrNull(draft.design),
      accent_color: textOrNull(draft.accentColor),
      font: textOrNull(draft.font),
      intro_text: textOrNull(draft.introText),
      closing_text: textOrNull(draft.closingText),
      footer_text: textOrNull(draft.footerText),
    },
  }
}
