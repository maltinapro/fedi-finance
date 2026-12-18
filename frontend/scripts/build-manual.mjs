// Builds the user manual (`manual/de/*.md`, `manual/en/*.md`) into static pages:
// `handbuch/<slug>/index.html` (German) and `en/manual/<slug>/index.html` (English), plus
// `manual/topics.generated.json` (help topic id -> URL per language, used by the app's "?" links).
// The generated files are git-ignored; `predev`, `prebuild`, `pretest` and `npm run manual` run this script. Vite picks
// the pages up as inputs (vite.config.ts). Same format and checks as the manual of PDFCraft (maltinapro/pdfcraft).
// Format rules (front matter, `{#id}` headings, `topic:`/`chapter:` links, allowed hosts, no raw HTML except <cite>):
// docs/frontend.md "Handbuch und Hilfe-Links". Every rule violation fails the build.
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { Marked, Renderer } from 'marked'

export const LANGS = ['de', 'en']
const BASE = { de: '/handbuch/', en: '/en/manual/' }
const OUT_DIRS = { de: 'handbuch', en: 'en/manual' }

// Links to other pages of the site that the manual may use
const INTERNAL_PAGES = new Set(['/', '/accounting', '/partners', '/more', '/more/company'])
// External links only to official sources and the services the app uses
const EXTERNAL_HOSTS = new Set([
  'www.gesetze-im-internet.de',
  'www.bundesfinanzministerium.de',
  'eur-lex.europa.eu',
  'www.bzst.de',
])
const MAIL_LINKS = new Set()

const TEXT = {
  de: {
    manual: 'Handbuch',
    skip: 'Zum Inhalt springen',
    breadcrumb: 'Brotkrumennavigation',
    contents: 'Inhalt',
    updated: 'Stand',
    otherLanguage: 'English',
    disclaimer:
      'Allgemeine Informationen in einfacher Sprache, keine Steuer- oder Rechtsberatung. Im Einzelfall fragen Sie bitte Ihre Steuerberatung.',
    reviewTitle: 'Fachlich noch nicht geprüft.',
    review: 'Eine Steuerberaterin oder ein Steuerberater hat diese Seite noch nicht geprüft.',
    chapters: 'Kapitel',
    chapterNav: 'Kapitelnavigation',
    previous: 'Zurück',
    next: 'Weiter',
    overview: 'Übersicht',
    openApp: 'Zur App',
    locale: 'de_DE',
  },
  en: {
    manual: 'Manual',
    skip: 'Skip to content',
    breadcrumb: 'Breadcrumb',
    contents: 'Contents',
    updated: 'Last updated',
    otherLanguage: 'Deutsch',
    disclaimer:
      'General information in plain language, not tax or legal advice. For your specific case, please ask your tax advisor.',
    reviewTitle: 'Not yet reviewed by a tax professional.',
    review: 'A tax advisor has not checked this page yet.',
    chapters: 'Chapters',
    chapterNav: 'Chapter navigation',
    previous: 'Previous',
    next: 'Next',
    overview: 'Overview',
    openApp: 'Back to the app',
    locale: 'en_US',
  },
}

const REQUIRED_KEYS = ['title', 'description', 'slug', 'counterpart', 'order', 'updated']
const OPTIONAL_KEYS = ['legal', 'review']
const ID = /^[a-z0-9]+(?:-[a-z0-9]+)*$/
const HEADING_ID = /\s*\{#([^}]*)\}\s*$/

const escapeHtml = (value) =>
  String(value)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')

export const pagePath = (lang, slug) => (slug === 'index' ? BASE[lang] : `${BASE[lang]}${slug}/`)

const formatDate = (lang, iso) =>
  new Intl.DateTimeFormat(lang === 'de' ? 'de-DE' : 'en-GB', {
    day: 'numeric',
    month: 'long',
    year: 'numeric',
    timeZone: 'UTC',
  }).format(new Date(`${iso}T00:00:00Z`))

function parseFrontMatter(source, file, errors) {
  const match = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?([\s\S]*)$/.exec(source)
  if (!match) {
    errors.push(`${file}: missing front matter (--- … ---)`)
    return null
  }
  const meta = {}
  for (const line of match[1].split(/\r?\n/)) {
    if (!line.trim()) continue
    const pair = /^([a-z]+):\s*(.*)$/.exec(line)
    if (!pair) {
      errors.push(`${file}: invalid front matter line "${line}"`)
      continue
    }
    const [, key, raw] = pair
    if (!REQUIRED_KEYS.includes(key) && !OPTIONAL_KEYS.includes(key))
      errors.push(`${file}: unknown front matter key "${key}"`)
    if (key in meta) errors.push(`${file}: duplicate front matter key "${key}"`)
    const quoted = /^(["'])(.*)\1$/.exec(raw.trim())
    meta[key] = quoted ? quoted[2] : raw.trim()
  }
  for (const key of REQUIRED_KEYS)
    if (!meta[key]) errors.push(`${file}: front matter key "${key}" is missing or empty`)
  for (const key of OPTIONAL_KEYS) {
    if (key in meta && meta[key] !== 'true' && meta[key] !== 'false')
      errors.push(`${file}: "${key}" must be true or false`)
    meta[key] = meta[key] === 'true'
  }
  const order = Number(meta.order)
  if (meta.order !== undefined && (!Number.isInteger(order) || order < 1))
    errors.push(`${file}: "order" must be a positive integer`)
  meta.order = order
  if (
    meta.updated &&
    (!/^\d{4}-\d{2}-\d{2}$/.test(meta.updated) ||
      Number.isNaN(Date.parse(`${meta.updated}T00:00:00Z`)))
  ) {
    errors.push(`${file}: "updated" must be a date (YYYY-MM-DD)`)
  }
  if (meta.description && meta.description.length > 170)
    errors.push(`${file}: "description" is longer than 170 characters`)
  return { meta, body: match[2] }
}

// Visits every token, including list items and table cells
function walk(tokens, visit, parents = []) {
  for (const token of tokens ?? []) {
    visit(token, parents)
    const inner = [...parents, token]
    if (token.tokens) walk(token.tokens, visit, inner)
    if (token.items) walk(token.items, visit, inner)
    if (token.type === 'table') {
      for (const cell of token.header) walk(cell.tokens, visit, inner)
      for (const row of token.rows) for (const cell of row) walk(cell.tokens, visit, inner)
    }
  }
}

// Text of rendered inline HTML (marked escapes literal < and >, so any left over belong to tags and are dropped)
const plainText = (html) => {
  let text = html
  let previous
  do {
    previous = text
    text = text.replace(/<[^>]*>/g, '')
  } while (text !== previous)
  return text.replace(/[<>]/g, '').trim()
}

// Keeps "§ 19", "19 %" and "1.000 €" on one line (non-breaking space)
const keepTogether = (text) =>
  text.replace(/(§§?) (?=\d)/g, '$1\u00a0').replace(/(\d) (?=[%€])/g, '$1\u00a0')

function lexPage(marked, page, errors) {
  const tokens = marked.lexer(page.body)
  const headings = []
  let parentId = `${page.slug}-part`
  const h4Count = new Map()
  walk(tokens, (token, parents) => {
    if (token.type === 'text' && !token.tokens?.length) token.text = keepTogether(token.text)
    if (token.type === 'html') {
      const html = token.text.trim()
      const inBlockquote = parents.some((parent) => parent.type === 'blockquote')
      if (!((html === '<cite>' || html === '</cite>') && inBlockquote)) {
        errors.push(
          `${page.file}: raw HTML is not allowed (only <cite> in quotes): ${html.slice(0, 60)}`,
        )
      }
    }
    if (token.type === 'image')
      errors.push(`${page.file}: images are not supported yet: ${token.href}`)
    if (token.type !== 'heading') return
    if (parents.length) errors.push(`${page.file}: headings must not be nested ("${token.text}")`)
    if (token.depth === 1 || token.depth > 4) {
      errors.push(`${page.file}: only ## to #### headings are allowed ("${token.text}")`)
      return
    }
    const match = HEADING_ID.exec(token.text)
    if (token.depth === 4) {
      if (match) errors.push(`${page.file}: #### headings get no {#id} ("${token.text}")`)
      const n = (h4Count.get(parentId) ?? 0) + 1
      h4Count.set(parentId, n)
      token.id = `${parentId}-${n}`
      return
    }
    if (!match) {
      errors.push(`${page.file}: heading without {#id}: "${token.text}"`)
      return
    }
    const id = match[1]
    if (!ID.test(id)) errors.push(`${page.file}: id "${id}" must be English kebab-case`)
    // Strip the {#id} from the heading text and its last inline token
    token.text = token.text.replace(HEADING_ID, '')
    const last = token.tokens.at(-1)
    if (last?.type === 'text') {
      last.text = last.text.replace(HEADING_ID, '')
      last.raw = last.raw.replace(HEADING_ID, '')
    }
    token.id = id
    parentId = id
    headings.push({ id, depth: token.depth, html: marked.parseInline(keepTogether(token.text)) })
  })
  return { tokens, headings }
}

function loadPages(root, errors) {
  const pages = {}
  for (const lang of LANGS) {
    const dir = join(root, 'manual', lang)
    if (!existsSync(dir)) {
      errors.push(`manual/${lang}/ is missing`)
      pages[lang] = []
      continue
    }
    pages[lang] = readdirSync(dir)
      .filter((name) => name.endsWith('.md'))
      .sort()
      .map((name) => {
        const file = `manual/${lang}/${name}`
        const parsed = parseFrontMatter(readFileSync(join(dir, name), 'utf8'), file, errors)
        if (!parsed) return null
        const slug = name.slice(0, -3)
        if (parsed.meta.slug !== slug)
          errors.push(`${file}: slug "${parsed.meta.slug}" must equal the file name "${slug}"`)
        if (slug !== 'index' && !ID.test(slug)) errors.push(`${file}: slug must be kebab-case`)
        return { lang, file, slug, ...parsed.meta, body: parsed.body }
      })
      .filter(Boolean)
      .sort((a, b) => a.order - b.order)
  }
  return pages
}

function checkStructure(pages, errors) {
  const bySlug = Object.fromEntries(
    LANGS.map((lang) => [lang, new Map(pages[lang].map((page) => [page.slug, page]))]),
  )
  for (const lang of LANGS) {
    const other = lang === 'de' ? 'en' : 'de'
    if (!bySlug[lang].has('index')) errors.push(`manual/${lang}/index.md is missing`)
    const orders = new Set()
    for (const page of pages[lang]) {
      if (orders.has(page.order)) errors.push(`${page.file}: order ${page.order} is used twice`)
      orders.add(page.order)
      const counterpart = bySlug[other].get(page.counterpart)
      if (!counterpart)
        errors.push(
          `${page.file}: counterpart "${page.counterpart}" does not exist in manual/${other}/`,
        )
      else if (counterpart.counterpart !== page.slug)
        errors.push(`${page.file}: ${counterpart.file} does not point back as its counterpart`)
      else if (counterpart.order !== page.order)
        errors.push(`${page.file}: order differs from ${counterpart.file}`)
      else if (counterpart.legal !== page.legal || counterpart.review !== page.review) {
        errors.push(`${page.file}: "legal"/"review" differ from ${counterpart.file}`)
      }
    }
    if (bySlug[lang].get('index') && bySlug[lang].get('index').order !== 1)
      errors.push(`manual/${lang}/index.md: order must be 1`)
  }
  return bySlug
}

function resolveLink(href, page, idIndex, bySlug, errors) {
  const topic = /^topic:(.+)$/.exec(href)
  if (topic) {
    const target = idIndex[page.lang].get(topic[1])
    if (!target) {
      errors.push(`${page.file}: unknown topic "${topic[1]}"`)
      return '#'
    }
    return target.slug === page.slug
      ? `#${topic[1]}`
      : `${pagePath(page.lang, target.slug)}#${topic[1]}`
  }
  const chapter = /^chapter:(.+)$/.exec(href)
  if (chapter) {
    if (!bySlug[page.lang].has(chapter[1]))
      errors.push(`${page.file}: unknown chapter "${chapter[1]}"`)
    return pagePath(page.lang, chapter[1])
  }
  if (href.startsWith('#')) {
    if (!page.ids.has(href.slice(1))) errors.push(`${page.file}: unknown anchor "${href}"`)
    return href
  }
  if (href.startsWith('/')) {
    if (!INTERNAL_PAGES.has(href.split('#')[0]))
      errors.push(
        `${page.file}: link to "${href}" is not allowed (use topic:/chapter: for the manual)`,
      )
    return href
  }
  if (MAIL_LINKS.has(href)) return href
  let url
  try {
    url = new URL(href)
  } catch {
    errors.push(`${page.file}: invalid link "${href}"`)
    return '#'
  }
  if (url.protocol !== 'https:' || !EXTERNAL_HOSTS.has(url.host))
    errors.push(`${page.file}: external link "${href}" is not allowed`)
  return url.href
}

function renderBody(marked, page, idIndex, bySlug, errors) {
  const renderer = {
    heading({ id, tokens, depth }) {
      return `<h${depth} id="${id}">${this.parser.parseInline(tokens)}</h${depth}>\n`
    },
    link({ href, title, tokens }) {
      const target = resolveLink(href, page, idIndex, bySlug, errors)
      const titleAttr = title ? ` title="${escapeHtml(title)}"` : ''
      return `<a href="${escapeHtml(target)}"${titleAttr}>${this.parser.parseInline(tokens)}</a>`
    },
    html({ text }) {
      return text.trim() === '<cite>' || text.trim() === '</cite>' ? text : ''
    },
    table(token) {
      // Wrapped so wide tables scroll inside the page instead of widening it
      return `<div class="manual-table">${Renderer.prototype.table.call(this, token)}</div>\n`
    },
  }
  const instance = new Marked({ gfm: true, renderer })
  return instance.parser(page.tokens)
}

// Table of contents: h2 with their h3 children
function toc(headings) {
  const items = []
  for (const heading of headings) {
    if (heading.depth === 2 || !items.length) items.push({ ...heading, children: [] })
    else items.at(-1).children.push(heading)
  }
  const link = (heading) => `<a href="#${heading.id}">${plainText(heading.html)}</a>`
  const children = (item) =>
    item.children.length
      ? `<ol>${item.children.map((child) => `<li>${link(child)}</li>`).join('')}</ol>`
      : ''
  return `<ol>${items.map((item) => `<li>${link(item)}${children(item)}</li>`).join('')}</ol>`
}

function shell(page, content, ctx) {
  const t = TEXT[page.lang]
  const { pages, bySlug } = ctx
  const other = page.lang === 'de' ? 'en' : 'de'
  const counterpart = bySlug[other].get(page.counterpart)
  const isIndex = page.slug === 'index'
  const fullTitle = isIndex
    ? `${page.title} | FediFinance`
    : `${page.title} – ${t.manual} | FediFinance`
  const index = pages[page.lang].indexOf(page)
  const previous = pages[page.lang][index - 1]
  const next = pages[page.lang][index + 1]
  const tocHtml = page.headings.length ? toc(page.headings) : ''
  const chapterList = isIndex
    ? `<section class="manual-chapters" aria-labelledby="manual-chapters">
        <h2 id="manual-chapters">${t.chapters}</h2>
        <ol>
${pages[page.lang]
  .filter((chapter) => chapter.slug !== 'index')
  .map(
    (chapter) =>
      `          <li><a href="${pagePath(page.lang, chapter.slug)}">${escapeHtml(chapter.title)}</a><span>${escapeHtml(keepTogether(chapter.description))}</span></li>`,
  )
  .join('\n')}
        </ol>
      </section>`
    : ''
  const breadcrumb = isIndex
    ? `<li aria-current="page">${t.manual}</li>`
    : `<li><a href="${BASE[page.lang]}">${t.manual}</a></li><li aria-current="page">${escapeHtml(page.title)}</li>`
  const pager = [
    previous
      ? `<a class="manual-pager-prev" href="${pagePath(page.lang, previous.slug)}" rel="prev"><span>${t.previous}</span>${escapeHtml(previous.title)}</a>`
      : '',
    isIndex ? '' : `<a class="manual-pager-overview" href="${BASE[page.lang]}">${t.overview}</a>`,
    next
      ? `<a class="manual-pager-next" href="${pagePath(page.lang, next.slug)}" rel="next"><span>${t.next}</span>${escapeHtml(next.title)}</a>`
      : '',
  ].join('')
  return `<!DOCTYPE html>
<html lang="${page.lang}">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <!-- Generated by scripts/build-manual.mjs from ${page.file}; edit the Markdown source, not this file -->
    <title>${escapeHtml(fullTitle)}</title>
    <meta name="description" content="${escapeHtml(page.description)}" />
    <meta name="robots" content="noindex" />
    <link rel="icon" type="image/svg+xml" href="/logo.svg" />
    <script src="/theme-init.js"></script>
    <link rel="stylesheet" href="/src/manual.css" />
  </head>
  <body>
    <a class="skip-link" href="#main">${t.skip}</a>
    <div class="manual-layout">
      ${
        tocHtml
          ? `<nav class="manual-toc manual-toc-side" aria-label="${t.contents}">
        <p class="manual-toc-title">${t.contents}</p>
        ${tocHtml}
      </nav>`
          : ''
      }
      <main class="page-main manual-main" id="main">
        <nav class="manual-breadcrumb" aria-label="${t.breadcrumb}"><ol>${breadcrumb}</ol></nav>
        <h1>${escapeHtml(keepTogether(page.title))}</h1>
        <p class="manual-meta">
          <span>${t.updated}: <time datetime="${page.updated}">${formatDate(page.lang, page.updated)}</time></span>
          <a href="${pagePath(other, counterpart.slug)}" hreflang="${other}" lang="${other}">${t.otherLanguage}</a>
        </p>
${page.review ? `        <p class="notice manual-review"><strong>${t.reviewTitle}</strong> ${t.review}</p>\n` : ''}${page.legal ? `        <p class="notice manual-disclaimer">${t.disclaimer}</p>\n` : ''}${
    tocHtml
      ? `        <details class="manual-toc manual-toc-compact">
          <summary>${t.contents}</summary>
          <nav aria-label="${t.contents}">${tocHtml}</nav>
        </details>\n`
      : ''
  }        <div class="manual-content">
${content}
        </div>
        ${chapterList}
        <p class="manual-cta"><a class="manual-button" href="/accounting">${t.openApp}</a></p>
        <nav class="manual-pager" aria-label="${t.chapterNav}">${pager}</nav>
      </main>
    </div>

  </body>
</html>
`
}

/**
 * Validates and renders the manual. Returns the pages and the topic map; with `write` it also writes the HTML pages
 * and `manual/topics.generated.json`. Throws one error that lists every problem.
 */
export function buildManual({
  root = resolve(dirname(fileURLToPath(import.meta.url)), '..'),
  write = true,
} = {}) {
  const errors = []
  const pages = loadPages(root, errors)
  const bySlug = checkStructure(pages, errors)
  const marked = new Marked({ gfm: true })

  // Headings and ids, unique per language across the whole manual
  const idIndex = { de: new Map(), en: new Map() }
  for (const lang of LANGS) {
    for (const page of pages[lang]) {
      const { tokens, headings } = lexPage(marked, page, errors)
      page.tokens = tokens
      page.headings = headings
      page.ids = new Set()
      walk(tokens, (token) => {
        if (token.type !== 'heading' || !token.id) return
        if (page.ids.has(token.id) || idIndex[lang].has(token.id))
          errors.push(`${page.file}: duplicate id "${token.id}"`)
        page.ids.add(token.id)
        idIndex[lang].set(token.id, page)
      })
      if (page.slug === 'index' && page.ids.has('manual-chapters'))
        errors.push(`${page.file}: the id "manual-chapters" is reserved`)
    }
  }
  // Counterpart pages have the same ids, so a help topic maps to the same anchor in both languages
  for (const page of pages.de) {
    const counterpart = bySlug.en.get(page.counterpart)
    if (!counterpart) continue
    const de = page.headings.map((heading) => heading.id)
    const en = counterpart.headings.map((heading) => heading.id)
    const missing = de.filter((id) => !en.includes(id))
    const extra = en.filter((id) => !de.includes(id))
    if (missing.length || extra.length) {
      errors.push(
        `${page.file} / ${counterpart.file}: ids differ (only DE: ${missing.join(', ') || '–'}; only EN: ${extra.join(', ') || '–'})`,
      )
    }
  }
  if (errors.length)
    throw new Error(`Manual has ${errors.length} problem(s):\n- ${errors.join('\n- ')}`)

  const ctx = { pages, bySlug }
  const output = []
  for (const lang of LANGS) {
    for (const page of pages[lang]) {
      const content = renderBody(marked, page, idIndex, bySlug, errors)
      const dir = page.slug === 'index' ? OUT_DIRS[lang] : `${OUT_DIRS[lang]}/${page.slug}`
      output.push({
        lang,
        slug: page.slug,
        path: pagePath(lang, page.slug),
        file: `${dir}/index.html`,
        html: shell(page, content, ctx),
      })
    }
  }
  if (errors.length)
    throw new Error(`Manual has ${errors.length} problem(s):\n- ${errors.join('\n- ')}`)

  const topics = {}
  for (const page of pages.de) {
    const counterpart = bySlug.en.get(page.counterpart)
    for (const heading of page.headings) {
      topics[heading.id] = {
        de: `${pagePath('de', page.slug)}#${heading.id}`,
        en: `${pagePath('en', counterpart.slug)}#${heading.id}`,
      }
    }
  }
  const sortedTopics = Object.fromEntries(
    Object.entries(topics).sort(([a], [b]) => a.localeCompare(b)),
  )
  // The app bundles the generated file, so it holds only the topics the app links to (HELP_TOPICS in src/lib/help.ts); every one of them must be a section of the manual
  const helpTopics = readHelpTopics(root)
  const missingTopics = (helpTopics ?? []).filter((topic) => !(topic in sortedTopics))
  if (missingTopics.length)
    throw new Error(`Manual has no section for the app's help topics: ${missingTopics.join(', ')}`)
  const appTopics = helpTopics
    ? Object.fromEntries(
        Object.entries(sortedTopics).filter(([topic]) => helpTopics.includes(topic)),
      )
    : sortedTopics

  if (write) {
    for (const lang of LANGS) rmSync(join(root, OUT_DIRS[lang]), { recursive: true, force: true })
    for (const page of output) {
      mkdirSync(dirname(join(root, page.file)), { recursive: true })
      writeFileSync(join(root, page.file), page.html)
    }
    writeFileSync(
      join(root, 'manual/topics.generated.json'),
      `${JSON.stringify(appTopics, null, 2)}\n`,
    )
  }
  return { pages: output, topics: sortedTopics, helpTopics: appTopics }
}

// Reads the topic ids from `HELP_TOPICS = [ ... ] as const` in src/lib/help.ts (null when the file is absent)
function readHelpTopics(root) {
  const file = join(root, 'src/lib/help.ts')
  if (!existsSync(file)) return null
  const list = /HELP_TOPICS = \[([\s\S]*?)\] as const/.exec(readFileSync(file, 'utf8'))
  if (!list) throw new Error(`${file}: HELP_TOPICS not found`)
  return [...list[1].matchAll(/'([a-z0-9-]+)'/g)].map((match) => match[1])
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const { pages } = buildManual()
    console.log(`Manual: ${pages.length} pages written`)
  } catch (error) {
    console.error(error.message)
    process.exit(1)
  }
}
