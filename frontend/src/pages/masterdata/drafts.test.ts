import { describe, expect, it } from 'vitest'
import type { Article, Company, Partner } from '../../api/masterdata.ts'
import { articleDataOfDraft, draftOfArticle, fractionDigitsOf } from './articleDraft.ts'
import { companyDataOfDraft, draftOfCompany, EMPTY_COMPANY } from './companyDraft.ts'
import { fieldLabel } from './formSupport.ts'
import { draftOfPartner, emptyPartnerDraft, partnerDataOfDraft } from './partnerDraft.ts'
import type { MessageKey } from '../../i18n/messages.ts'
import { translate } from '../../i18n/messages.ts'

const meta = {
  version: 3,
  valid_from: '2026-01-01T00:00:00Z',
  valid_to: null,
  changed_by: 'ada',
}
const t = (key: MessageKey, params?: Record<string, string | number>) =>
  translate('de', key, params)

describe('fieldLabel', () => {
  it('names plain fields and list items by their API path', () => {
    expect(fieldLabel('name', t)).toBe('Name')
    expect(fieldLabel('address.postal_code', t)).toBe('Postleitzahl')
    expect(fieldLabel('contacts[0].email', t)).toBe('Ansprechpartner 1: E-Mail')
    expect(fieldLabel('bank_accounts[1].iban', t)).toBe('Bankverbindung 2: IBAN')
    expect(fieldLabel('managing_directors[0]', t)).toBe('Person 1')
  })
})

describe('partner drafts', () => {
  it('presets the role of a new partner by the tab', () => {
    expect(emptyPartnerDraft('supplier')).toMatchObject({ supplier: true, customer: false })
  })

  it('round-trips a stored partner and keeps empty optional fields null', () => {
    const partner: Partner = {
      ...meta,
      id: 'p1',
      name: ' Acme ',
      customer: true,
      supplier: false,
      payment_terms_days: 14,
      contacts: [{ name: 'Bob', email: 'bob@acme.test' }],
    }
    const data = partnerDataOfDraft(draftOfPartner(partner), false)
    expect(data).toMatchObject({
      name: 'Acme',
      number: null,
      payment_terms_days: 14,
      e_invoice_profile: null,
      address: { country: 'DE', city: null },
      contacts: [{ name: 'Bob', email: 'bob@acme.test', role: null, phone: null }],
    })
  })
})

describe('article drafts', () => {
  it('keeps amounts as decimal strings', () => {
    const article: Article = {
      ...meta,
      id: 'a1',
      name: 'Beratung',
      unit: 'h',
      unit_price: '99.5000',
      tax_rate: '19',
    }
    expect(articleDataOfDraft(draftOfArticle(article), true)).toEqual({
      name: 'Beratung',
      sku: null,
      description: null,
      unit: 'h',
      unit_price: '99.5000',
      tax_rate: '19',
      revenue_account: null,
      archived: true,
    })
  })

  it('shows at least two but never hides decimal places', () => {
    expect(fractionDigitsOf('10')).toBe(2)
    expect(fractionDigitsOf('0.12345')).toBe(5)
    expect(fractionDigitsOf('x')).toBe(2)
  })
})

function storedCompany(extra: Partial<Company> = {}): Company {
  return {
    ...meta,
    name: 'Acme GmbH',
    legal_form: 'gmbh',
    address: { country: 'DE' },
    currency: 'EUR',
    fiscal_year_start_month: 1,
    features: {
      bookkeeping: 'double_entry',
      charges_vat: true,
      register_details: true,
      small_business_note: false,
    },
    ...extra,
  }
}

describe('company drafts', () => {
  it('starts with the defaults of an unconfigured company', () => {
    expect(EMPTY_COMPANY).toMatchObject({ country: 'DE', currency: 'EUR', fiscalYearStartMonth: 1 })
  })

  it('round-trips a stored company including the appearance and lists', () => {
    const company: Company = {
      ...meta,
      name: 'Acme GmbH',
      legal_form: 'gmbh',
      address: { country: 'DE', city: 'Berlin' },
      currency: 'EUR',
      fiscal_year_start_month: 4,
      managing_directors: ['Ada'],
      bank_accounts: [{ iban: 'DE02120300000000202051', bic: 'BYLADEM1001' }],
      appearance: { accent_color: '#0b57d0', design: 'modern' },
      tax: {
        tax_mode: 'regular',
        chart_of_accounts: 'skr04',
        vat_period: 'quarterly',
        onboarding_completed: true,
      },
      visibility: { email: 'partner', vat_id: 'public', bank_accounts: 'partner' },
      features: {
        bookkeeping: 'double_entry',
        charges_vat: true,
        register_details: true,
        small_business_note: false,
      },
    }
    const data = companyDataOfDraft(draftOfCompany(company))
    expect(data).toMatchObject({
      name: 'Acme GmbH',
      fiscal_year_start_month: 4,
      managing_directors: ['Ada'],
      address: { city: 'Berlin', street: null, country: 'DE' },
      bank_accounts: [{ iban: 'DE02120300000000202051', bic: 'BYLADEM1001', bank_name: null }],
      appearance: { accent_color: '#0b57d0', design: 'modern', font: null },
      tax: {
        tax_mode: 'regular',
        chart_of_accounts: 'skr04',
        vat_period: 'quarterly',
        onboarding_completed: true,
      },
      visibility: {
        address: 'private',
        email: 'partner',
        vat_id: 'public',
        bank_accounts: 'partner',
        register: 'private',
      },
    })
  })

  it('defaults the tax profile and visibility of a company that has none', () => {
    const data = companyDataOfDraft(draftOfCompany(storedCompany()))
    expect(data.tax).toEqual({
      tax_mode: 'regular',
      chart_of_accounts: null,
      vat_period: null,
      onboarding_completed: false,
    })
    expect(Object.values(data.visibility ?? {})).toEqual(Array(9).fill('private'))
  })

  it('drops the filing period of a small business', () => {
    const company = storedCompany({
      tax: { tax_mode: 'small_business', vat_period: 'yearly', onboarding_completed: true },
    })
    expect(companyDataOfDraft(draftOfCompany(company)).tax).toMatchObject({
      tax_mode: 'small_business',
      vat_period: null,
      onboarding_completed: true,
    })
  })
})
