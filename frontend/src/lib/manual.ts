import type { Locale } from '../i18n/messages.ts'
import type { HelpTopic } from './help.ts'
import topics from '../../manual/topics.generated.json'

/**
 * Pages of the manual are static HTML generated from `frontend/manual/` (`scripts/build-manual.mjs`); the build also
 * writes `manual/topics.generated.json` (topic id -> URL per language), which this module bundles.
 */
const TOPIC_URLS: Partial<Record<string, Record<Locale, string>>> = topics

/** Start page of the manual in the language of the user interface. */
export function manualHref(locale: Locale): string {
  return locale === 'de' ? '/handbuch/' : '/en/manual/'
}

/** URL of the manual section of a topic (with its `#id` anchor), or undefined when the manual has none. */
export function helpHref(topic: HelpTopic, locale: Locale): string | undefined {
  return TOPIC_URLS[topic]?.[locale]
}
