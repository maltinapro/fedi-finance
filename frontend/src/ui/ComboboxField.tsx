import { useEffect, useId, useRef, useState, type KeyboardEvent } from 'react'
import { AppIcon } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import type { HelpTopic } from '../lib/help.ts'
import { matchOptions, type ComboboxOption } from '../lib/matchOptions.ts'
import { HelpLink } from './HelpLink.tsx'

interface Props {
  label: string
  name: string
  options: readonly ComboboxOption[]
  /** Value of the chosen option, or empty. */
  value: string
  onChange: (value: string) => void
  required?: boolean
  error?: string
  /** Manual section; shows a "?" next to the label. */
  help?: HelpTopic
  placeholder?: string
}

/**
 * Searchable select for long lists (WAI-ARIA combobox with a listbox popup). Typing filters the options; only a chosen
 * option or a completely typed value counts, so an unfinished search never leaves the previous choice in place.
 */
export function ComboboxField({
  label,
  name,
  options,
  value,
  onChange,
  required,
  error,
  help,
  placeholder,
}: Props) {
  const { t } = useI18n()
  const id = useId()
  const labelId = `${id}-label`
  const listId = `${id}-list`
  const errorId = `${id}-error`
  const optionId = (option: ComboboxOption) => `${id}-option-${option.value}`
  const popup = useRef<HTMLDivElement>(null)
  const [open, setOpen] = useState(false)
  /** What the person types; `null` = the chosen option is shown. */
  const [draft, setDraft] = useState<string | null>(null)
  /** Highlighted option; -1 = none, so Enter never picks an account nobody asked for. */
  const [active, setActive] = useState(-1)

  const matches = draft === null ? options : matchOptions(options, draft)
  const selected = options.find((option) => option.value === value)
  const current = open ? matches[active] : undefined
  const currentId = current && optionId(current)

  useEffect(() => {
    if (open) popup.current?.scrollIntoView?.({ block: 'nearest' })
  }, [open])
  useEffect(() => {
    if (currentId) document.getElementById(currentId)?.scrollIntoView?.({ block: 'nearest' })
  }, [currentId])

  const show = () => {
    setActive(options.findIndex((option) => option.value === value))
    setOpen(true)
  }
  const close = () => {
    setOpen(false)
    setDraft(null)
  }
  const choose = (option: ComboboxOption) => {
    onChange(option.value)
    close()
  }

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      if (!open) show()
      else if (matches.length > 0) {
        const last = matches.length - 1
        setActive(
          event.key === 'ArrowDown'
            ? active >= last
              ? 0
              : active + 1
            : active <= 0
              ? last
              : active - 1,
        )
      }
    } else if (event.key === 'Enter' && open) {
      event.preventDefault()
      if (current) choose(current)
    } else if (event.key === 'Escape' && open) {
      event.preventDefault()
      close()
    }
  }

  return (
    <div className={`field${error ? ' field-invalid' : ''}`}>
      <div className="field-label">
        <label id={labelId} htmlFor={id}>
          {label}
          {required && <span className="field-required"> ({t('form.required')})</span>}
        </label>
        {help && <HelpLink topic={help} label={label} />}
      </div>
      <div className="combobox">
        <input
          id={id}
          name={name}
          data-field={name}
          type="text"
          role="combobox"
          autoComplete="off"
          required={required}
          placeholder={placeholder}
          value={draft ?? selected?.label ?? value}
          aria-expanded={open}
          aria-controls={open && matches.length > 0 ? listId : undefined}
          aria-autocomplete="list"
          aria-activedescendant={currentId}
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? errorId : undefined}
          onClick={(event) => {
            if (open) return
            event.currentTarget.select()
            show()
          }}
          onChange={(event) => {
            setDraft(event.target.value)
            setActive(event.target.value.trim() ? 0 : -1)
            setOpen(true)
          }}
          onKeyDown={onKeyDown}
          onBlur={() => {
            if (draft !== null) {
              const typed = draft.trim()
              onChange(
                options.find((option) => option.value === typed || option.label === typed)?.value ??
                  '',
              )
            }
            close()
          }}
        />
        <span className="combobox-icon">
          <AppIcon name="search" size={20} />
        </span>
        {open && (
          // Keeps the focus in the input, so a click on an option or the scrollbar does not close the list first.
          <div ref={popup} className="combobox-popup" onMouseDown={(e) => e.preventDefault()}>
            {matches.length > 0 ? (
              <ul id={listId} role="listbox" aria-labelledby={labelId}>
                {matches.map((option, index) => (
                  <li
                    key={option.value}
                    id={optionId(option)}
                    role="option"
                    aria-selected={option.value === value}
                    data-active={index === active || undefined}
                    onClick={() => choose(option)}
                  >
                    {option.label}
                  </li>
                ))}
              </ul>
            ) : (
              <output>{t('form.noMatches')}</output>
            )}
          </div>
        )}
      </div>
      {error && (
        <p id={errorId} className="field-error">
          {error}
        </p>
      )}
    </div>
  )
}
