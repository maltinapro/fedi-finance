import { useState } from 'react'
import { useI18n } from '../i18n/I18nProvider.tsx'
import type { HelpTopic } from '../lib/help.ts'
import { formatDecimal, parseAmountInput } from '../lib/money.ts'
import { TextField } from './TextField.tsx'

interface Props {
  label: string
  name: string
  /** Canonical decimal string (`1234.50`) or empty. */
  value: string
  onChange: (value: string) => void
  required?: boolean
  error?: string
  /** Decimal places shown when the field is not being edited (default 2). */
  fractionDigits?: number
  /** Manual section; shows a "?" next to the label. */
  help?: HelpTopic
}

/**
 * Amount input in the notation of the language (`1.234,50`). The form state holds the canonical decimal string the
 * API expects; what the person typed stays visible until the field loses focus.
 */
export function MoneyField({
  label,
  name,
  value,
  onChange,
  required,
  error,
  fractionDigits = 2,
  help,
}: Props) {
  const { t, locale } = useI18n()
  const [draft, setDraft] = useState<string | null>(null)
  const [invalid, setInvalid] = useState(false)

  const shown = draft ?? (value === '' ? '' : formatDecimal(value, locale, fractionDigits))

  return (
    <TextField
      label={label}
      name={name}
      required={required}
      help={help}
      inputMode="decimal"
      autoComplete="off"
      className="amount"
      value={shown}
      error={error ?? (invalid ? t('form.invalidAmount') : undefined)}
      onChange={(event) => {
        const text = event.target.value
        setDraft(text)
        const parsed = text.trim() === '' ? '' : parseAmountInput(text, locale)
        setInvalid(false)
        onChange(parsed ?? '')
      }}
      onBlur={() => {
        if (draft === null) return
        const parsed = draft.trim() === '' ? '' : parseAmountInput(draft, locale)
        setInvalid(parsed === null)
        if (parsed !== null) setDraft(null)
      }}
    />
  )
}
