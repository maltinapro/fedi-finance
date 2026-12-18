import { useId, type SelectHTMLAttributes } from 'react'
import { useI18n } from '../i18n/I18nProvider.tsx'
import type { HelpTopic } from '../lib/help.ts'
import { HelpLink } from './HelpLink.tsx'

interface Props extends Omit<SelectHTMLAttributes<HTMLSelectElement>, 'id' | 'onChange'> {
  label: string
  options: readonly { value: string; label: string }[]
  value: string
  onChange: (value: string) => void
  error?: string
  hint?: string
  /** Manual section; shows a "?" next to the label. */
  help?: HelpTopic
  /** Adds an empty first option with this text (e.g. "Please choose"). */
  placeholder?: string
}

/** Labeled select with the look of `TextField`; `name` doubles as `data-field`. */
export function SelectField({
  label,
  options,
  value,
  onChange,
  error,
  hint,
  help,
  placeholder,
  required,
  name,
  ...props
}: Props) {
  const { t } = useI18n()
  const id = useId()
  const hintId = `${id}-hint`
  const errorId = `${id}-error`
  const describedBy = [hint ? hintId : null, error ? errorId : null].filter(Boolean).join(' ')
  return (
    <div className={`field${error ? ' field-invalid' : ''}`}>
      <div className="field-label">
        <label htmlFor={id}>
          {label}
          {required && <span className="field-required"> ({t('form.required')})</span>}
        </label>
        {help && <HelpLink topic={help} label={label} />}
      </div>
      <select
        {...props}
        id={id}
        name={name}
        data-field={name}
        value={value}
        required={required}
        onChange={(event) => onChange(event.target.value)}
        aria-invalid={error ? true : undefined}
        aria-describedby={describedBy || undefined}
      >
        {placeholder !== undefined && <option value="">{placeholder}</option>}
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
      {hint && (
        <p id={hintId} className="field-hint">
          {hint}
        </p>
      )}
      {error && (
        <p id={errorId} className="field-error">
          {error}
        </p>
      )}
    </div>
  )
}
