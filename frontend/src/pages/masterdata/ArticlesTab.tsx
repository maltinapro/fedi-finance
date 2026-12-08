import { useApi } from '../../api/ApiProvider.tsx'
import {
  articleHistory,
  dataOf,
  listArticles,
  saveArticle,
  type Article,
} from '../../api/masterdata.ts'
import { Chip } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { formatDecimal } from '../../lib/money.ts'
import type { Column } from '../../ui/DataTable.tsx'
import { fractionDigitsOf } from './articleDraft.ts'
import { ArticleForm } from './ArticleForm.tsx'
import { MasterdataTab } from './MasterdataTab.tsx'

export function ArticlesTab() {
  const { t, locale } = useI18n()
  const api = useApi()

  const columns: Column<Article>[] = [
    { key: 'name', header: t('articles.col.name'), cell: (a) => a.name, sortValue: (a) => a.name },
    {
      key: 'sku',
      header: t('articles.col.sku'),
      cell: (a) => a.sku ?? '–',
      sortValue: (a) => a.sku ?? '',
    },
    { key: 'unit', header: t('articles.col.unit'), cell: (a) => a.unit },
    {
      key: 'price',
      header: t('articles.col.price'),
      numeric: true,
      cell: (a) => formatDecimal(a.unit_price, locale, fractionDigitsOf(a.unit_price)),
    },
    {
      key: 'tax',
      header: t('articles.col.tax'),
      numeric: true,
      cell: (a) => `${formatDecimal(a.tax_rate, locale, fractionDigitsOf(a.tax_rate, 0))} %`,
    },
    {
      key: 'status',
      header: t('partners.col.status'),
      cell: (a) => <Chip kind="status">{t(a.archived ? 'list.archived' : 'list.active')}</Chip>,
    },
  ]

  return (
    <MasterdataTab<Article>
      name="articles"
      caption={t('articles.caption')}
      searchLabel={t('articles.search')}
      createLabel={t('articles.new')}
      itemName={(a) => a.name}
      columns={columns}
      fetchPage={(query, signal) => listArticles(api, query, signal)}
      fetchHistory={(id, signal) => articleHistory(api, id, signal)}
      setArchived={(a, archived) => saveArticle(api, a.id, { ...dataOf(a), archived })}
      renderForm={(props) => <ArticleForm article={props.item} {...props} />}
    />
  )
}
