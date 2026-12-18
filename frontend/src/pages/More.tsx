import { Link } from 'react-router'
import { useAccess } from '../auth/Access.tsx'
import { Card, Chip } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { MORE_ENTRIES, visible } from '../nav.ts'

export function More() {
  const { t, locale } = useI18n()
  const { can } = useAccess()
  const entries = visible(MORE_ENTRIES, can)
  return (
    <>
      <h1>{t('more.title')}</h1>
      <Card heading={t('more.settings')}>
        <p>{t('more.settingsText')}</p>
      </Card>
      {entries.length === 0 ? (
        <p className="page-lead">{t('more.noEntries')}</p>
      ) : (
        <ul className="more-list">
          {entries.map((entry) => (
            <li key={entry.key}>
              {entry.staticHref ? (
                <a href={entry.staticHref(locale)}>{t(entry.label)}</a>
              ) : entry.path ? (
                <Link to={entry.path}>{t(entry.label)}</Link>
              ) : (
                <>
                  <span>{t(entry.label)}</span>
                  <Chip>{t('more.soon')}</Chip>
                </>
              )}
            </li>
          ))}
        </ul>
      )}
    </>
  )
}
