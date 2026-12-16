import { useState } from 'react'
import { savePartner, type EInvoiceProfile, type Partner } from '../../api/masterdata.ts'
import { useApi } from '../../api/ApiProvider.tsx'
import { Banner, Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { CheckboxField } from '../../ui/CheckboxField.tsx'
import { ErrorSummary } from '../../ui/ErrorSummary.tsx'
import { SelectField } from '../../ui/SelectField.tsx'
import { TextAreaField } from '../../ui/TextAreaField.tsx'
import { TextField } from '../../ui/TextField.tsx'
import { issuesOf, useSaveForm } from './formSupport.ts'
import { VatCheck } from './VatCheck.tsx'
import {
  draftOfPartner,
  EMPTY_CONTACT,
  emptyPartnerDraft,
  partnerDataOfDraft,
  type PartnerDraft,
} from './partnerDraft.ts'

const PROFILES: readonly EInvoiceProfile[] = ['xrechnung', 'zugferd', 'pdf']

interface Props {
  partner: Partner | null
  /** Role preset for a new partner (the tab it was created from). */
  defaultKind: 'customer' | 'supplier'
  readOnly: boolean
  onSaved: () => void
  onCancel: () => void
}

/** Create/edit form of a business partner; read-only (all fields disabled) without `masterdata.write`. */
export function PartnerForm({ partner, defaultKind, readOnly, onSaved, onCancel }: Props) {
  const { t } = useI18n()
  const api = useApi()
  const [draft, setDraft] = useState<PartnerDraft>(() =>
    partner ? draftOfPartner(partner) : emptyPartnerDraft(defaultKind),
  )
  const set = <K extends keyof PartnerDraft>(key: K, value: PartnerDraft[K]) =>
    setDraft((current) => ({ ...current, [key]: value }))
  const setContact = (index: number, key: keyof (typeof draft.contacts)[number], value: string) =>
    setDraft((current) => ({
      ...current,
      contacts: current.contacts.map((contact, i) =>
        i === index ? { ...contact, [key]: value } : contact,
      ),
    }))

  const form = useSaveForm({
    validate: () => {
      const errors: Record<string, string> = {}
      if (draft.name.trim() === '') errors.name = t('form.requiredError')
      if (!draft.customer && !draft.supplier) errors.customer = t('partners.kindRequired')
      const days = draft.paymentTermsDays.trim()
      if (days !== '' && !/^\d+$/.test(days)) errors.payment_terms_days = t('form.invalidNumber')
      draft.contacts.forEach((contact, index) => {
        if (contact.name.trim() === '') errors[`contacts[${index}].name`] = t('form.requiredError')
      })
      return errors
    },
    build: () => partnerDataOfDraft(draft, partner?.archived ?? false),
    save: (body) => savePartner(api, partner?.id ?? null, body),
    onSaved,
  })
  const { errors } = form

  return (
    <form onSubmit={form.submit} noValidate>
      <h2>
        {t(
          partner
            ? readOnly
              ? 'partners.viewTitle'
              : 'partners.editTitle'
            : 'partners.createTitle',
        )}
      </h2>
      {readOnly && <Banner>{t('form.readOnly')}</Banner>}
      {partner?.source === 'federated' && (
        <Banner tone="info">
          {t('partners.federated.notice', { domain: partner.federation_domain ?? '' })}
        </Banner>
      )}
      <ErrorSummary issues={issuesOf(errors, t)} />
      {form.failure && <Banner tone="error">{form.failure}</Banner>}
      <fieldset className="form-set" disabled={readOnly || form.pending}>
        <Card heading={t('partners.section.basics')}>
          <div className="form-grid">
            <TextField
              label={t('field.name')}
              name="name"
              required
              value={draft.name}
              error={errors.name}
              onChange={(e) => set('name', e.target.value)}
            />
            <TextField
              label={t('field.number')}
              name="number"
              value={draft.number}
              error={errors.number}
              onChange={(e) => set('number', e.target.value)}
            />
            <CheckboxField
              label={t('field.customer')}
              name="customer"
              checked={draft.customer}
              error={errors.customer}
              onChange={(checked) => set('customer', checked)}
            />
            <CheckboxField
              label={t('field.supplier')}
              name="supplier"
              checked={draft.supplier}
              onChange={(checked) => set('supplier', checked)}
            />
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
          </div>
        </Card>
        <Card heading={t('partners.section.address')}>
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
              maxLength={2}
              value={draft.country}
              error={errors['address.country']}
              onChange={(e) => set('country', e.target.value.toUpperCase())}
            />
          </div>
        </Card>
        <Card heading={t('partners.section.billing')}>
          <div className="form-grid">
            <TextField
              label={t('field.vatId')}
              name="vat_id"
              value={draft.vatId}
              error={errors.vat_id}
              onChange={(e) => set('vatId', e.target.value)}
            />
            <TextField
              label={t('field.buyerReference')}
              name="buyer_reference"
              value={draft.buyerReference}
              error={errors.buyer_reference}
              onChange={(e) => set('buyerReference', e.target.value)}
            />
            <SelectField
              label={t('field.eInvoiceProfile')}
              name="e_invoice_profile"
              placeholder={t('einvoice.none')}
              options={PROFILES.map((value) => ({ value, label: t(`einvoice.${value}`) }))}
              value={draft.eInvoiceProfile}
              error={errors.e_invoice_profile}
              onChange={(value) => set('eInvoiceProfile', value as EInvoiceProfile | '')}
            />
            <TextField
              label={t('field.paymentTermsDays')}
              name="payment_terms_days"
              inputMode="numeric"
              value={draft.paymentTermsDays}
              error={errors.payment_terms_days}
              onChange={(e) => set('paymentTermsDays', e.target.value)}
            />
          </div>
        </Card>
        <VatCheck vatId={draft.vatId} partnerId={partner?.id ?? null} />
        <Card heading={t('partners.section.contacts')}>
          {draft.contacts.map((contact, index) => {
            const label = t('field.contact', { n: index + 1 })
            return (
              <fieldset className="form-item" key={index}>
                <legend>{label}</legend>
                <div className="form-grid">
                  <TextField
                    label={t('field.name')}
                    name={`contacts[${index}].name`}
                    required
                    value={contact.name}
                    error={errors[`contacts[${index}].name`]}
                    onChange={(e) => setContact(index, 'name', e.target.value)}
                  />
                  <TextField
                    label={t('field.role')}
                    name={`contacts[${index}].role`}
                    value={contact.role}
                    error={errors[`contacts[${index}].role`]}
                    onChange={(e) => setContact(index, 'role', e.target.value)}
                  />
                  <TextField
                    label={t('field.email')}
                    name={`contacts[${index}].email`}
                    type="email"
                    value={contact.email}
                    error={errors[`contacts[${index}].email`]}
                    onChange={(e) => setContact(index, 'email', e.target.value)}
                  />
                  <TextField
                    label={t('field.phone')}
                    name={`contacts[${index}].phone`}
                    type="tel"
                    value={contact.phone}
                    error={errors[`contacts[${index}].phone`]}
                    onChange={(e) => setContact(index, 'phone', e.target.value)}
                  />
                </div>
                <Button
                  variant="text"
                  label={t('action.removeItem', { item: label })}
                  onClick={() =>
                    setDraft((current) => ({
                      ...current,
                      contacts: current.contacts.filter((_, i) => i !== index),
                    }))
                  }
                >
                  {t('action.remove')}
                </Button>
              </fieldset>
            )
          })}
          {errors.contacts && <p className="field-error">{errors.contacts}</p>}
          <Button
            variant="tonal"
            onClick={() => setDraft((c) => ({ ...c, contacts: [...c.contacts, EMPTY_CONTACT] }))}
          >
            {t('partners.addContact')}
          </Button>
        </Card>
        <Card>
          <TextAreaField
            label={t('field.notes')}
            name="notes"
            value={draft.notes}
            error={errors.notes}
            onChange={(e) => set('notes', e.target.value)}
          />
        </Card>
      </fieldset>
      <div className="form-actions">
        {!readOnly && (
          <Button type="submit" disabled={form.pending}>
            {t(form.pending ? 'action.saving' : 'action.save')}
          </Button>
        )}
        <Button variant="text" onClick={onCancel}>
          {t(readOnly ? 'action.back' : 'action.cancel')}
        </Button>
      </div>
    </form>
  )
}
