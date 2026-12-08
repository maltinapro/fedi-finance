import { Button } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'

interface Props {
  page: number
  perPage: number
  total: number
  onPage: (page: number) => void
}

/** Previous/next buttons with "page x of y"; renders nothing while everything fits on one page. */
export function Pagination({ page, perPage, total, onPage }: Props) {
  const { t, formatNumber } = useI18n()
  const pages = Math.max(1, Math.ceil(total / perPage))
  if (pages <= 1) return null
  return (
    <nav className="pagination" aria-label={t('list.pagination')}>
      <Button variant="tonal" disabled={page <= 1} onClick={() => onPage(page - 1)}>
        {t('list.previous')}
      </Button>
      <span aria-live="polite">
        {t('list.pageInfo', { page, pages, total: formatNumber(total) })}
      </span>
      <Button variant="tonal" disabled={page >= pages} onClick={() => onPage(page + 1)}>
        {t('list.next')}
      </Button>
    </nav>
  )
}
