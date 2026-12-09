import { useId, useState, type InputHTMLAttributes } from 'react'
import { useI18n } from '../i18n/I18nProvider.tsx'

interface Props extends Omit<InputHTMLAttributes<HTMLInputElement>, 'id' | 'type' | 'onChange'> {
  label: string
  /** The chosen file, or `null` if the choice was cleared. */
  onFile: (file: File | null) => void
  error?: string
}

/**
 * Labeled file picker; `name` doubles as `data-field`. The native input stays the focus and click target (transparent,
 * stretched over the picker, also accepts dropped files); button and file name are only its visual face.
 */
export function FileField({ label, onFile, error, name, disabled, ...props }: Props) {
  const { t } = useI18n()
  const id = useId()
  const errorId = `${id}-error`
  const [fileName, setFileName] = useState<string | null>(null)
  const [dragOver, setDragOver] = useState(false)
  const classes = [
    'file-picker',
    fileName && 'file-picker-chosen',
    dragOver && 'file-picker-dragover',
    disabled && 'file-picker-disabled',
  ]
  return (
    <div className={`field${error ? ' field-invalid' : ''}`}>
      <label htmlFor={id}>{label}</label>
      <div className={classes.filter(Boolean).join(' ')}>
        <input
          {...props}
          id={id}
          type="file"
          name={name}
          data-field={name}
          disabled={disabled}
          className="file-picker-input"
          onChange={(event) => {
            const file = event.target.files?.[0] ?? null
            setFileName(file?.name ?? null)
            setDragOver(false)
            onFile(file)
          }}
          onDragEnter={() => setDragOver(true)}
          onDragLeave={() => setDragOver(false)}
          onDrop={() => setDragOver(false)}
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? errorId : undefined}
        />
        <span className="file-picker-button" aria-hidden="true">
          <svg
            width={18}
            height={18}
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.75"
            strokeLinecap="round"
            strokeLinejoin="round"
            focusable="false"
          >
            <path d="M12 15V4" />
            <path d="m7 9 5-5 5 5" />
            <path d="M4 20h16" />
          </svg>
          {t('file.choose')}
        </span>
        <span className="file-picker-name" aria-hidden="true">
          {fileName ?? t('file.none')}
        </span>
        <span className="file-picker-drop" aria-hidden="true">
          {t('file.drop')}
        </span>
      </div>
      {error && (
        <p id={errorId} className="field-error">
          {error}
        </p>
      )}
    </div>
  )
}
