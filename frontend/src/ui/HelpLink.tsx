import { AppIcon } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import type { HelpTopic } from '../lib/help.ts'
import { helpHref } from '../lib/manual.ts'

interface Props {
  topic: HelpTopic
  /** What the help is about (the field label); read out by screen readers. */
  label: string
}

/** "?" that opens the matching manual section in a new tab, so a half-filled form is not lost. */
export function HelpLink({ topic, label }: Props) {
  const { t, locale } = useI18n()
  const href = helpHref(topic, locale)
  if (!href) return null
  const text = t('help.open', { label })
  return (
    <a
      className="help-link"
      href={href}
      target="_blank"
      rel="noopener"
      aria-label={text}
      title={text}
    >
      <AppIcon name="help" size={16} />
    </a>
  )
}
