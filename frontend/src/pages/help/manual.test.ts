import { Marked, type Tokens } from 'marked'
import { describe, expect, it } from 'vitest'
import { HELP_TOPICS, helpHref } from '../../lib/help.ts'
import { chapterSlugs, headingsOf, renderChapter, sourceOf } from './manual.ts'

const LOCALES = ['de', 'en'] as const
const LEAD_IN = { de: 'In einfachen Worten', en: 'In plain words' }

describe('manual sources', () => {
  it('has the same chapters in German and English', () => {
    expect(chapterSlugs('en')).toEqual(chapterSlugs('de'))
    expect(chapterSlugs('de').length).toBeGreaterThan(0)
  })

  for (const slug of chapterSlugs('de')) {
    it(`${slug}: section ids are unique and identical in both languages`, () => {
      const ids = LOCALES.map((locale) =>
        headingsOf(sourceOf(locale, slug) ?? '')
          .filter((heading) => heading.depth > 1)
          .map((heading) => heading.id),
      )
      expect(ids[0]).toEqual(ids[1])
      expect(ids[0]).not.toContain('')
      expect(new Set(ids[0]).size).toBe(ids[0].length)
    })

    for (const locale of LOCALES) {
      it(`${slug} (${locale}): every section starts with a plain-language lead-in and cites a statute`, () => {
        const tokens = new Marked().lexer(sourceOf(locale, slug) ?? '')
        tokens.forEach((token, index) => {
          if (token.type !== 'heading' || (token as Tokens.Heading).depth < 2) return
          const next = tokens.slice(index + 1).find((candidate) => candidate.type !== 'space')
          expect(next?.type, token.raw).toBe('blockquote')
          expect(next?.raw, token.raw).toContain(LEAD_IN[locale])
        })
        expect(sourceOf(locale, slug)).toMatch(/§ \d+/)
      })
    }
  }

  it('renders headings with ids, anchors and scrollable tables', () => {
    const chapter = renderChapter('de', 'accounts')
    expect(chapter?.html).toContain('<h2 id="number" tabindex="-1">Feld: Kontonummer')
    expect(chapter?.html).toContain('<div class="manual-table"><table>')
    expect(renderChapter('de', 'does-not-exist')).toBeNull()
  })
})

describe('help topics', () => {
  for (const locale of LOCALES) {
    it(`every topic points to a section that exists (${locale})`, () => {
      for (const [topic, { chapter, id }] of Object.entries(HELP_TOPICS)) {
        const ids = headingsOf(sourceOf(locale, chapter) ?? '').map((heading) => heading.id)
        expect(ids, topic).toContain(id)
      }
    })
  }

  it('builds the link to a section', () => {
    expect(helpHref('accounts.number')).toBe('/help/accounts#number')
  })
})
