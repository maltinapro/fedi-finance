import { Marked } from 'marked'
import { describe, expect, it } from 'vitest'
import { HELP_TOPICS } from './help.ts'
import { helpHref, manualHref } from './manual.ts'

const LANGS = ['de', 'en'] as const
const LEAD_IN = { de: 'In einfachen Worten', en: 'In plain words' }
const SOURCES = import.meta.glob('../../manual/*/*.md', {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>

function pages(lang: (typeof LANGS)[number]) {
  const prefix = `../../manual/${lang}/`
  return Object.entries(SOURCES)
    .filter(([path]) => path.startsWith(prefix))
    .map(([path, source]) => ({ slug: path.slice(prefix.length, -'.md'.length), source }))
    .sort((a, b) => a.slug.localeCompare(b.slug))
}

describe('help topics', () => {
  it('are unique English kebab-case ids', () => {
    expect(new Set(HELP_TOPICS).size).toBe(HELP_TOPICS.length)
    for (const topic of HELP_TOPICS) expect(topic).toMatch(/^[a-z0-9]+(?:-[a-z0-9]+)*$/)
  })

  it('have a section in the manual in both languages (scripts/build-manual.mjs generates the map)', () => {
    for (const topic of HELP_TOPICS) {
      const de = helpHref(topic, 'de')
      const en = helpHref(topic, 'en')
      expect(de, topic).toMatch(new RegExp(`^/handbuch/[a-z0-9-]*/?#${topic}$`))
      expect(en, topic).toMatch(new RegExp(`^/en/manual/[a-z0-9-]*/?#${topic}$`))
    }
  })

  it('has a start page per language', () => {
    expect(manualHref('de')).toBe('/handbuch/')
    expect(manualHref('en')).toBe('/en/manual/')
  })
})

describe('manual sources', () => {
  it('has the same chapters in German and English', () => {
    expect(pages('en').map((page) => page.slug)).toEqual(pages('de').map((page) => page.slug))
  })

  for (const lang of LANGS) {
    for (const { slug, source } of pages(lang)) {
      it(`${lang}/${slug}: every section starts with a plain-language lead-in`, () => {
        const tokens = new Marked().lexer(source.replace(/^---[\s\S]*?\n---\n/, ''))
        let sections = 0
        tokens.forEach((token, index) => {
          if (token.type !== 'heading' || token.depth !== 2) return
          sections += 1
          const next = tokens.slice(index + 1).find((candidate) => candidate.type !== 'space')
          expect(next?.type, token.raw).toBe('blockquote')
          expect(next?.raw, token.raw).toContain(LEAD_IN[lang])
        })
        expect(sections).toBeGreaterThan(0)
        if (slug !== 'index') expect(source).toMatch(/§ \d+/)
      })
    }
  }
})
