import { useId, type InputHTMLAttributes } from 'react'
import { useI18n } from '../i18n/I18nProvider.tsx'
import type { HelpTopic } from '../lib/help.ts'
import { HelpLink } from './HelpLink.tsx'

interface Props extends Omit<InputHTMLAttributes<HTMLInputElement>, 'id'> {
  label: string
  /** Server- or client-side message; shown only when set (the caller decides when a field counts as touched). */
  error?: string
  hint?: string
  /** Manual section; shows a "?" next to the label. */
  help?: HelpTopic
}

/** Labeled input with hint and error. `name` doubles as `data-field`, so a form can focus the field of an API error. */
export function TextField({ label, error, hint, help, required, name, ...props }: Props) {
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
      <input
        {...props}
        id={id}
        name={name}
        data-field={name}
        required={required}
        aria-invalid={error ? true : undefined}
        aria-describedby={describedBy || undefined}
      />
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
