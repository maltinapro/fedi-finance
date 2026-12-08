import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import { saveArticle, type Article } from '../../api/masterdata.ts'
import { Banner, Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { ErrorSummary } from '../../ui/ErrorSummary.tsx'
import { MoneyField } from '../../ui/MoneyField.tsx'
import { TextAreaField } from '../../ui/TextAreaField.tsx'
import { TextField } from '../../ui/TextField.tsx'
import {
  articleDataOfDraft,
  draftOfArticle,
  EMPTY_ARTICLE,
  fractionDigitsOf,
  type ArticleDraft,
} from './articleDraft.ts'
import { issuesOf, useSaveForm } from './formSupport.ts'

interface Props {
  article: Article | null
  readOnly: boolean
  onSaved: () => void
  onCancel: () => void
}

/** Create/edit form of an article; read-only (all fields disabled) without `masterdata.write`. */
export function ArticleForm({ article, readOnly, onSaved, onCancel }: Props) {
  const { t } = useI18n()
  const api = useApi()
  const [draft, setDraft] = useState<ArticleDraft>(() =>
    article ? draftOfArticle(article) : EMPTY_ARTICLE,
  )
  const [priceDigits] = useState(() => fractionDigitsOf(draft.unitPrice))
  const set = <K extends keyof ArticleDraft>(key: K, value: ArticleDraft[K]) =>
    setDraft((current) => ({ ...current, [key]: value }))

  const form = useSaveForm({
    validate: () => {
      const errors: Record<string, string> = {}
      if (draft.name.trim() === '') errors.name = t('form.requiredError')
      if (draft.unit.trim() === '') errors.unit = t('form.requiredError')
      if (draft.unitPrice === '') errors.unit_price = t('form.requiredError')
      if (draft.taxRate === '') errors.tax_rate = t('form.requiredError')
      return errors
    },
    build: () => articleDataOfDraft(draft, article?.archived ?? false),
    save: (body) => saveArticle(api, article?.id ?? null, body),
    onSaved,
  })
  const { errors } = form

  return (
    <form onSubmit={form.submit} noValidate>
      <h2>
        {t(
          article
            ? readOnly
              ? 'articles.viewTitle'
              : 'articles.editTitle'
            : 'articles.createTitle',
        )}
      </h2>
      {readOnly && <Banner>{t('form.readOnly')}</Banner>}
      <ErrorSummary issues={issuesOf(errors, t)} />
      {form.failure && <Banner tone="error">{form.failure}</Banner>}
      <fieldset className="form-set" disabled={readOnly || form.pending}>
        <Card>
          <div className="form-grid">
            <TextField
              label={t('field.name')}
              name="name"
              required
              value={draft.name}
              error={errors.name}
              onChange={(e) => set('name', e.target.value)}
            />
            <TextField
              label={t('field.sku')}
              name="sku"
              value={draft.sku}
              error={errors.sku}
              onChange={(e) => set('sku', e.target.value)}
            />
            <TextField
              label={t('field.unit')}
              name="unit"
              required
              value={draft.unit}
              error={errors.unit}
              onChange={(e) => set('unit', e.target.value)}
            />
            <MoneyField
              label={t('field.unitPrice')}
              name="unit_price"
              required
              fractionDigits={priceDigits}
              value={draft.unitPrice}
              error={errors.unit_price}
              onChange={(value) => set('unitPrice', value)}
            />
            <MoneyField
              label={t('field.taxRate')}
              name="tax_rate"
              required
              value={draft.taxRate}
              error={errors.tax_rate}
              onChange={(value) => set('taxRate', value)}
            />
            <TextField
              label={t('field.revenueAccount')}
              name="revenue_account"
              inputMode="numeric"
              hint={t('articles.revenueAccountHint')}
              value={draft.revenueAccount}
              error={errors.revenue_account}
              onChange={(e) => set('revenueAccount', e.target.value)}
            />
          </div>
          <TextAreaField
            label={t('field.description')}
            name="description"
            value={draft.description}
            error={errors.description}
            onChange={(e) => set('description', e.target.value)}
          />
        </Card>
      </fieldset>
      <div className="form-actions">
        {!readOnly && (
          <Button type="submit" disabled={form.pending}>
            {t(form.pending ? 'action.saving' : 'action.save')}
          </Button>
        )}
        <Button variant="text" onClick={onCancel}>
          {t(readOnly ? 'action.back' : 'action.cancel')}
        </Button>
      </div>
    </form>
  )
}
