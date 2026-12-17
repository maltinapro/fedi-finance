import { Marked, type Tokens } from 'marked'
import type { Locale } from '../../i18n/messages.ts'

/** Markdown sources: `frontend/manual/<lang>/<chapter>.md`, bundled as text (the Help page is loaded lazily). */
const SOURCES = import.meta.glob('../../../manual/*/*.md', {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>

export interface Heading {
  id: string
  title: string
  depth: number
}

export interface Chapter {
  slug: string
  title: string
  headings: Heading[]
  html: string
}

const HEADING_ID = /\s*\{#([a-z0-9-]+)\}\s*$/

/** Headings carry their id as `## Title {#id}`; the id is the same in German and English (it is the link target). */
const marked = new Marked({
  gfm: true,
  renderer: {
    heading({ tokens, depth }) {
      const inline = this.parser.parseInline(tokens)
      const found = HEADING_ID.exec(inline)
      const text = inline.replace(HEADING_ID, '')
      return found
        ? `<h${depth} id="${found[1]}" tabindex="-1">${text}<a class="manual-anchor" href="#${found[1]}" aria-hidden="true" tabindex="-1">#</a></h${depth}>\n`
        : `<h${depth}>${text}</h${depth}>\n`
    },
  },
})

export function sourceOf(locale: Locale, slug: string): string | undefined {
  return SOURCES[`../../../manual/${locale}/${slug}.md`]
}

export function chapterSlugs(locale: Locale): string[] {
  const prefix = `../../../manual/${locale}/`
  return Object.keys(SOURCES)
    .filter((path) => path.startsWith(prefix))
    .map((path) => path.slice(prefix.length, -'.md'.length))
    .sort()
}

/** Heading tokens of a chapter (depth 1 to 3) with their ids. */
export function headingsOf(markdown: string): Heading[] {
  return marked
    .lexer(markdown)
    .filter((token): token is Tokens.Heading => token.type === 'heading')
    .map((token) => {
      const found = HEADING_ID.exec(token.text)
      return { id: found?.[1] ?? '', title: token.text.replace(HEADING_ID, ''), depth: token.depth }
    })
}

export function renderChapter(locale: Locale, slug: string): Chapter | null {
  const markdown = sourceOf(locale, slug)
  if (markdown === undefined) return null
  const headings = headingsOf(markdown)
  const html = marked
    .parse(markdown, { async: false })
    .replaceAll('<table>', '<div class="manual-table"><table>')
    .replaceAll('</table>', '</table></div>')
  return { slug, title: headings[0]?.title ?? slug, headings, html }
}
