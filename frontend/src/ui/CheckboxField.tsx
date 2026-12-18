import { useId, type InputHTMLAttributes } from 'react'
import type { HelpTopic } from '../lib/help.ts'
import { HelpLink } from './HelpLink.tsx'

interface Props extends Omit<InputHTMLAttributes<HTMLInputElement>, 'id' | 'type' | 'onChange'> {
  label: string
  checked: boolean
  onChange: (checked: boolean) => void
  error?: string
  /** Manual section; shows a "?" next to the label. */
  help?: HelpTopic
}

/** Labeled checkbox; `name` doubles as `data-field`. */
export function CheckboxField({ label, checked, onChange, error, help, name, ...props }: Props) {
  const id = useId()
  const errorId = `${id}-error`
  return (
    <div className={`field field-check${error ? ' field-invalid' : ''}`}>
      <div className="field-check-row">
        <input
          {...props}
          id={id}
          type="checkbox"
          name={name}
          data-field={name}
          checked={checked}
          onChange={(event) => onChange(event.target.checked)}
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? errorId : undefined}
        />
        <label htmlFor={id}>{label}</label>
        {help && <HelpLink topic={help} label={label} />}
      </div>
      {error && (
        <p id={errorId} className="field-error">
          {error}
        </p>
      )}
    </div>
  )
}
