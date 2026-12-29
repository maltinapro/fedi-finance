import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { ACCOUNTS_KEY, listActiveAccounts } from '../../api/accounts.ts'
import { useApi } from '../../api/ApiProvider.tsx'
import { createRule } from '../../api/postings.ts'
import { Banner, Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { ComboboxField } from '../../ui/ComboboxField.tsx'
import { ErrorSummary } from '../../ui/ErrorSummary.tsx'
import { TextField } from '../../ui/TextField.tsx'
import { issuesOf, useSaveForm } from '../masterdata/formSupport.ts'
import { describeCreateRuleError } from './postingErrors.ts'

const MAX_PATTERN = 200

interface Props {
  onSaved: () => void
  onCancel: () => void
}

/** A rule written by a person (`bookings.write`); it is active at once. */
export function RuleForm({ onSaved, onCancel }: Props) {
  const { t } = useI18n()
  const api = useApi()
  const [pattern, setPattern] = useState('')
  const [debit, setDebit] = useState('')
  const [credit, setCredit] = useState('')

  const accounts = useQuery({
    queryKey: [...ACCOUNTS_KEY, 'active'],
    queryFn: ({ signal }) => listActiveAccounts(api, signal),
  })
  const options = (accounts.data ?? []).map((a) => ({
    value: a.number,
    label: `${a.number} ${a.name}`,
  }))

  const form = useSaveForm({
    validate: () => {
      const errors: Record<string, string> = {}
      const required = t('form.requiredError')
      if (pattern.trim() === '') errors.pattern = required
      if (debit === '') errors.debit_account = required
      if (credit === '') errors.credit_account = required
      else if (credit === debit) errors.credit_account = t('rules.sameAccount')
      return errors
    },
    build: () => ({ pattern: pattern.trim(), debit_account: debit, credit_account: credit }),
    save: (body) => createRule(api, body),
    onSaved,
    describe: (error) => describeCreateRuleError(error, t),
  })
  const { errors } = form

  return (
    <form onSubmit={form.submit} noValidate>
      <h2>{t('rules.newTitle')}</h2>
      <ErrorSummary issues={issuesOf(errors, t)} />
      {form.failure && <Banner tone="error">{form.failure}</Banner>}
      {accounts.isError && <Banner tone="error">{t('journal.accountsFailed')}</Banner>}
      <fieldset className="form-set" disabled={form.pending}>
        <Card>
          <div className="form-grid">
            <TextField
              label={t('field.pattern')}
              name="pattern"
              help="rule-pattern"
              required
              maxLength={MAX_PATTERN}
              hint={t('rules.patternHint')}
              value={pattern}
              error={errors.pattern}
              onChange={(e) => setPattern(e.target.value)}
            />
            <ComboboxField
              label={t('field.debitAccount')}
              name="debit_account"
              help="rule-accounts"
              required
              placeholder={t('journal.accountSearch')}
              options={options}
              value={debit}
              error={errors.debit_account}
              onChange={setDebit}
            />
            <ComboboxField
              label={t('field.creditAccount')}
              name="credit_account"
              required
              placeholder={t('journal.accountSearch')}
              options={options}
              value={credit}
              error={errors.credit_account}
              onChange={setCredit}
            />
          </div>
        </Card>
      </fieldset>
      <div className="form-actions">
        <Button type="submit" disabled={form.pending}>
          {t(form.pending ? 'action.saving' : 'action.save')}
        </Button>
        <Button variant="text" onClick={onCancel}>
          {t('action.cancel')}
        </Button>
      </div>
    </form>
  )
}
