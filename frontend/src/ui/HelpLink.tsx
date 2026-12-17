import { helpHref, type HelpTopic } from '../lib/help.ts'
import { useI18n } from '../i18n/I18nProvider.tsx'

interface Props {
  topic: HelpTopic
  /** What the help is about (the field label); read out by screen readers. */
  label: string
}

/** Round "?" that opens the matching manual section in a new tab, so a half-filled form is not lost. */
export function HelpLink({ topic, label }: Props) {
  const { t } = useI18n()
  return (
    <a
      className="help-link"
      href={helpHref(topic)}
      target="_blank"
      rel="noopener"
      aria-label={t('help.open', { label })}
      title={t('help.open', { label })}
    >
      ?
    </a>
  )
}
