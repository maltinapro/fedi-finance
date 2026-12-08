import type { EInvoiceProfile, Partner, PartnerData } from '../../api/masterdata.ts'
import { textOrNull } from './formSupport.ts'

export interface ContactDraft {
  name: string
  role: string
  email: string
  phone: string
}

/** Form state of a partner: every field is text so inputs stay controlled. */
export interface PartnerDraft {
  name: string
  customer: boolean
  supplier: boolean
  number: string
  street: string
  postalCode: string
  city: string
  country: string
  email: string
  phone: string
  vatId: string
  buyerReference: string
  eInvoiceProfile: EInvoiceProfile | ''
  paymentTermsDays: string
  contacts: ContactDraft[]
  notes: string
}

export const EMPTY_CONTACT: ContactDraft = { name: '', role: '', email: '', phone: '' }

export function emptyPartnerDraft(kind: 'customer' | 'supplier' = 'customer'): PartnerDraft {
  return {
    name: '',
    customer: kind === 'customer',
    supplier: kind === 'supplier',
    number: '',
    street: '',
    postalCode: '',
    city: '',
    country: 'DE',
    email: '',
    phone: '',
    vatId: '',
    buyerReference: '',
    eInvoiceProfile: '',
    paymentTermsDays: '',
    contacts: [],
    notes: '',
  }
}

export function draftOfPartner(partner: Partner): PartnerDraft {
  return {
    name: partner.name,
    customer: partner.customer ?? false,
    supplier: partner.supplier ?? false,
    number: partner.number ?? '',
    street: partner.address?.street ?? '',
    postalCode: partner.address?.postal_code ?? '',
    city: partner.address?.city ?? '',
    country: partner.address?.country ?? 'DE',
    email: partner.email ?? '',
    phone: partner.phone ?? '',
    vatId: partner.vat_id ?? '',
    buyerReference: partner.buyer_reference ?? '',
    eInvoiceProfile: partner.e_invoice_profile ?? '',
    paymentTermsDays: partner.payment_terms_days?.toString() ?? '',
    contacts: (partner.contacts ?? []).map((contact) => ({
      name: contact.name,
      role: contact.role ?? '',
      email: contact.email ?? '',
      phone: contact.phone ?? '',
    })),
    notes: partner.notes ?? '',
  }
}

/** The request body for the draft; `archived` stays what it was (archiving has its own action). */
export function partnerDataOfDraft(draft: PartnerDraft, archived: boolean): PartnerData {
  return {
    name: draft.name.trim(),
    customer: draft.customer,
    supplier: draft.supplier,
    archived,
    number: textOrNull(draft.number),
    address: {
      street: textOrNull(draft.street),
      postal_code: textOrNull(draft.postalCode),
      city: textOrNull(draft.city),
      country: draft.country.trim() || 'DE',
    },
    email: textOrNull(draft.email),
    phone: textOrNull(draft.phone),
    vat_id: textOrNull(draft.vatId),
    buyer_reference: textOrNull(draft.buyerReference),
    e_invoice_profile: draft.eInvoiceProfile === '' ? null : draft.eInvoiceProfile,
    payment_terms_days:
      draft.paymentTermsDays.trim() === '' ? null : Number(draft.paymentTermsDays),
    contacts: draft.contacts.map((contact) => ({
      name: contact.name.trim(),
      role: textOrNull(contact.role),
      email: textOrNull(contact.email),
      phone: textOrNull(contact.phone),
    })),
    notes: textOrNull(draft.notes),
  }
}
