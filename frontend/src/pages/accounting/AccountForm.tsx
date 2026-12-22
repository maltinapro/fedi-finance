import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import {
  ACCOUNT_KINDS,
  createAccount,
  updateAccount,
  type Account,
  type AccountKind,
} from '../../api/accounts.ts'
import { Banner, Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { CheckboxField } from '../../ui/CheckboxField.tsx'
import { ErrorSummary } from '../../ui/ErrorSummary.tsx'
import { SelectField } from '../../ui/SelectField.tsx'
import { TextField } from '../../ui/TextField.tsx'
import { issuesOf, useSaveForm } from '../masterdata/formSupport.ts'
import { describeAccountError, describeUpdateError } from './accountErrors.ts'

const NUMBER = /^[0-9]{4,8}$/
const MAX_NAME = 200

interface Props {
  account: Account | null
  readOnly: boolean
  onSaved: () => void
  onCancel: () => void
}

/** Create/edit form of an account; the number is fixed after creation, read-only without `bookings.write`. */
export function AccountForm({ account, readOnly, onSaved, onCancel }: Props) {
  const { t } = useI18n()
  const api = useApi()
  const [number, setNumber] = useState(account?.number ?? '')
  const [name, setName] = useState(account?.name ?? '')
  const [kind, setKind] = useState<AccountKind | ''>(account?.type ?? '')
  const [active, setActive] = useState(account?.active ?? true)

  const form = useSaveForm({
    validate: () => {
      const errors: Record<string, string> = {}
      if (!account && !NUMBER.test(number.trim())) errors.number = t('accounts.numberInvalid')
      if (name.trim() === '') errors.name = t('form.requiredError')
      else if (name.trim().length > MAX_NAME) errors.name = t('accounts.nameTooLong')
      if (kind === '') errors.type = t('form.requiredError')
      return errors
    },
    build: () => ({ number: number.trim(), name: name.trim(), type: kind as AccountKind, active }),
    save: ({ number: no, ...rest }) =>
      account
        ? updateAccount(api, account.number, rest)
        : createAccount(api, { number: no, name: rest.name, type: rest.type }),
    onSaved,
    describe: (error) => (account ? describeUpdateError : describeAccountError)(error, t),
  })
  const { errors } = form

  return (
    <form onSubmit={form.submit} noValidate>
      <h2>
        {t(
          account
            ? readOnly
              ? 'accounts.viewTitle'
              : 'accounts.editTitle'
            : 'accounts.createTitle',
        )}
      </h2>
      {readOnly && <Banner>{t('form.readOnly')}</Banner>}
      <ErrorSummary issues={issuesOf(errors, t)} />
      {form.failure && <Banner tone="error">{form.failure}</Banner>}
      <fieldset className="form-set" disabled={readOnly || form.pending}>
        <Card>
          <div className="form-grid">
            <TextField
              label={t('field.accountNumber')}
              name="number"
              help="account-number"
              required
              inputMode="numeric"
              disabled={account !== null}
              hint={t(account ? 'accounts.numberFixed' : 'accounts.numberHint')}
              value={number}
              error={errors.number}
              onChange={(e) => setNumber(e.target.value)}
            />
            <TextField
              label={t('field.name')}
              name="name"
              help="account-name"
              required
              maxLength={MAX_NAME}
              value={name}
              error={errors.name}
              onChange={(e) => setName(e.target.value)}
            />
            <SelectField
              label={t('field.accountType')}
              name="type"
              help="account-type"
              required
              placeholder={t('form.choose')}
              options={ACCOUNT_KINDS.map((value) => ({
                value,
                label: t(`accounts.type.${value}`),
              }))}
              value={kind}
              error={errors.type}
              onChange={(value) => setKind(value as AccountKind | '')}
            />
          </div>
          {account && (
            <CheckboxField
              label={t('accounts.activeLabel')}
              name="active"
              help="account-status"
              checked={active}
              onChange={setActive}
            />
          )}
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
