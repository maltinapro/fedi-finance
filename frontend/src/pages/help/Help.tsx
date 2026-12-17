import { useEffect, useMemo } from 'react'
import { Link, useLocation, useParams } from 'react-router'
import { EmptyState } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { chapterSlugs, renderChapter } from './manual.ts'

/** Chapter list of the manual (`/help`). */
export function HelpIndex() {
  const { t, locale } = useI18n()
  const chapters = useMemo(
    () =>
      chapterSlugs(locale).flatMap((slug) => {
        const chapter = renderChapter(locale, slug)
        return chapter ? [chapter] : []
      }),
    [locale],
  )
  return (
    <>
      <h1>{t('help.title')}</h1>
      <p className="page-lead">{t('help.lead')}</p>
      <ul className="more-list">
        {chapters.map((chapter) => (
          <li key={chapter.slug}>
            <Link to={`/help/${chapter.slug}`}>{chapter.title}</Link>
          </li>
        ))}
      </ul>
    </>
  )
}

/**
 * One chapter of the manual (`/help/:chapter#section`). The Markdown comes from `frontend/manual/<lang>/`; the
 * browser does not scroll to the section on its own because the content is rendered after the route change.
 */
export function HelpChapter() {
  const { t, locale } = useI18n()
  const { chapter: slug = '' } = useParams()
  const { hash } = useLocation()
  const chapter = useMemo(() => renderChapter(locale, slug), [locale, slug])

  useEffect(() => {
    if (!chapter || hash === '') return
    const target = document.getElementById(decodeURIComponent(hash.slice(1)))
    target?.scrollIntoView()
    target?.focus({ preventScroll: true })
  }, [chapter, hash])

  if (!chapter) {
    return (
      <EmptyState icon="documents" title={t('help.notFound')} text={t('help.notFoundText')}>
        <Link to="/help">{t('help.title')}</Link>
      </EmptyState>
    )
  }
  const sections = chapter.headings.filter((heading) => heading.depth === 2 && heading.id !== '')
  return (
    <>
      <p className="manual-crumbs">
        <Link to="/help">{t('help.title')}</Link>
      </p>
      <div className="manual">
        <nav className="manual-toc" aria-label={t('help.toc')}>
          <details>
            <summary>{t('help.toc')}</summary>
            <ol>
              {sections.map((section) => (
                <li key={section.id}>
                  <a href={`#${section.id}`}>{section.title}</a>
                </li>
              ))}
            </ol>
          </details>
        </nav>
        {/* trusted: the Markdown sources are part of the build, no user input */}
        <article className="manual-body" dangerouslySetInnerHTML={{ __html: chapter.html }} />
      </div>
    </>
  )
}
