/**
 * Help topics: a field's "?" link opens the matching section of the manual (`frontend/manual/<lang>/<chapter>.md`,
 * heading id `{#id}`). A topic is the id of that heading (English kebab-case, the same in German and English), so the
 * manual build (`scripts/build-manual.mjs`) fails when a topic has no section. Add a topic here whenever a field or
 * action gets a manual section (AGENTS.md, "Keep the manual current"). Same mechanism as PDFCraft.
 */
export const HELP_TOPICS = [
  'why-accounts',
  'chart-of-accounts',
  'account-number',
  'account-name',
  'account-type',
  'account-types',
  'account-chart',
  'account-status',
  'accounts-import',
  'accounts-reset',
  'journal',
  'fiscal-year',
  'booking-date',
  'voucher-number',
  'counterparty',
  'booking-text',
  'posting-account',
  'posting-side',
  'posting-amount',
  'posting-rules',
  'learned-rules',
  'rule-pattern',
  'rule-accounts',
] as const

export type HelpTopic = (typeof HELP_TOPICS)[number]
