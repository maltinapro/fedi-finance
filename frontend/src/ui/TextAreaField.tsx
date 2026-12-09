import { useId, type TextareaHTMLAttributes } from 'react'
import { useI18n } from '../i18n/I18nProvider.tsx'

interface Props extends Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, 'id'> {
  label: string
  error?: string
  hint?: string
}

/** Labeled multi-line input with the look of `TextField`; `name` doubles as `data-field`. */
export function TextAreaField({ label, error, hint, required, name, rows = 3, ...props }: Props) {
  const { t } = useI18n()
  const id = useId()
  const hintId = `${id}-hint`
  const errorId = `${id}-error`
  const describedBy = [hint ? hintId : null, error ? errorId : null].filter(Boolean).join(' ')
  return (
    <div className={`field${error ? ' field-invalid' : ''}`}>
      <label htmlFor={id}>
        {label}
        {required && <span className="field-required"> ({t('form.required')})</span>}
      </label>
      <textarea
        {...props}
        id={id}
        name={name}
        rows={rows}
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
