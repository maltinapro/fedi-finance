import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import { addFederatedPartner, type FederatedPartner } from '../../api/masterdata.ts'
import { useAccess } from '../../auth/Access.tsx'
import { Banner, Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { CheckboxField } from '../../ui/CheckboxField.tsx'
import { ErrorSummary } from '../../ui/ErrorSummary.tsx'
import { TextField } from '../../ui/TextField.tsx'
import { issuesOf, useSaveForm } from './formSupport.ts'

interface Props {
  onSaved: () => void
  onCancel: () => void
}

/** E04-04: adds a partner by the domain of its FediFinance instance; needs `masterdata.write` and `federation.manage`. */
export function FederatedPartnerForm({ onSaved, onCancel }: Props) {
  const { t } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const [domain, setDomain] = useState('')
  const [customer, setCustomer] = useState(true)
  const [supplier, setSupplier] = useState(false)
  const [added, setAdded] = useState<FederatedPartner | null>(null)

  const form = useSaveForm({
    validate: () => {
      const errors: Record<string, string> = {}
      if (domain.trim() === '') errors.domain = t('form.requiredError')
      if (!customer && !supplier) errors.customer = t('partners.kindRequired')
      return errors
    },
    build: () => ({ domain: domain.trim().toLowerCase(), customer, supplier }),
    save: (body) => addFederatedPartner(api, body),
    onSaved: setAdded,
  })

  if (added) {
    return (
      <Card heading={t('partners.federated.addedTitle', { name: added.partner.name })}>
        <p aria-live="polite">
          {t(`partners.federated.link.${added.link.state}`, { domain: added.link.domain })}
        </p>
        <div className="form-actions">
          <Button onClick={onSaved}>{t('action.back')}</Button>
        </div>
      </Card>
    )
  }

  if (!can('federation.manage')) {
    return (
      <Card heading={t('partners.federated.addTitle')}>
        <Banner tone="info">{t('partners.federated.forbidden')}</Banner>
        <div className="form-actions">
          <Button variant="text" onClick={onCancel}>
            {t('action.back')}
          </Button>
        </div>
      </Card>
    )
  }

  return (
    <form onSubmit={form.submit} noValidate>
      <Card heading={t('partners.federated.addTitle')}>
        <p>{t('partners.federated.text')}</p>
        <ErrorSummary issues={issuesOf(form.errors, t)} />
        {form.failure && <Banner tone="error">{form.failure}</Banner>}
        <TextField
          label={t('partners.federated.domain')}
          hint={t('partners.federated.domainHint')}
          name="domain"
          value={domain}
          required
          autoComplete="off"
          inputMode="url"
          error={form.errors.domain}
          onChange={(event) => setDomain(event.target.value)}
        />
        <CheckboxField
          label={t('partners.kind.customer')}
          name="customer"
          checked={customer}
          error={form.errors.customer}
          onChange={setCustomer}
        />
        <CheckboxField
          label={t('partners.kind.supplier')}
          name="supplier"
          checked={supplier}
          onChange={setSupplier}
        />
        <div className="form-actions">
          <Button type="submit" disabled={form.pending}>
            {t(form.pending ? 'partners.federated.adding' : 'partners.federated.add')}
          </Button>
          <Button variant="text" onClick={onCancel}>
            {t('action.cancel')}
          </Button>
        </div>
      </Card>
    </form>
  )
}
