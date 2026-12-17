/**
 * Help topics: a field's "?" link opens the matching section of the manual (`frontend/manual/<lang>/<chapter>.md`,
 * heading id `{#id}`). Every topic must exist in both languages; `pages/help/manual.test.ts` checks that. Add a topic
 * here whenever a field or action gets a manual section (AGENTS.md, "Keep the manual current").
 */
export const HELP_TOPICS = {
  'accounts.why': { chapter: 'accounts', id: 'why' },
  'accounts.plan': { chapter: 'accounts', id: 'plan' },
  'accounts.number': { chapter: 'accounts', id: 'number' },
  'accounts.name': { chapter: 'accounts', id: 'name' },
  'accounts.type': { chapter: 'accounts', id: 'type' },
  'accounts.types': { chapter: 'accounts', id: 'types' },
  'accounts.chart': { chapter: 'accounts', id: 'chart' },
  'accounts.status': { chapter: 'accounts', id: 'status' },
  'accounts.import': { chapter: 'accounts', id: 'import' },
} as const satisfies Record<string, { chapter: string; id: string }>

export type HelpTopic = keyof typeof HELP_TOPICS

/** Route of the manual section; the page chooses the language of the user interface. */
export function helpHref(topic: HelpTopic): string {
  const { chapter, id } = HELP_TOPICS[topic]
  return `/help/${chapter}#${id}`
}
