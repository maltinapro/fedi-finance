import { useId, type InputHTMLAttributes } from 'react'

interface Props extends Omit<InputHTMLAttributes<HTMLInputElement>, 'id' | 'type' | 'onChange'> {
  label: string
  /** The chosen file, or `null` if the choice was cleared. */
  onFile: (file: File | null) => void
  error?: string
}

/** Labeled file picker; `name` doubles as `data-field`. */
export function FileField({ label, onFile, error, name, ...props }: Props) {
  const id = useId()
  const errorId = `${id}-error`
  return (
    <div className={`field${error ? ' field-invalid' : ''}`}>
      <label htmlFor={id}>{label}</label>
      <input
        {...props}
        id={id}
        type="file"
        name={name}
        data-field={name}
        onChange={(event) => onFile(event.target.files?.[0] ?? null)}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? errorId : undefined}
      />
      {error && (
        <p id={errorId} className="field-error">
          {error}
        </p>
      )}
    </div>
  )
}
