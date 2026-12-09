import type { Article, ArticleData } from '../../api/masterdata.ts'
import { parseDecimal } from '../../lib/money.ts'
import { textOrNull } from './formSupport.ts'

export interface ArticleDraft {
  name: string
  sku: string
  description: string
  unit: string
  /** Canonical decimal strings, as the API expects them. */
  unitPrice: string
  taxRate: string
  revenueAccount: string
}

export const EMPTY_ARTICLE: ArticleDraft = {
  name: '',
  sku: '',
  description: '',
  unit: '',
  unitPrice: '',
  taxRate: '19',
  revenueAccount: '',
}

export function draftOfArticle(article: Article): ArticleDraft {
  return {
    name: article.name,
    sku: article.sku ?? '',
    description: article.description ?? '',
    unit: article.unit,
    unitPrice: article.unit_price,
    taxRate: article.tax_rate,
    revenueAccount: article.revenue_account ?? '',
  }
}

export function articleDataOfDraft(draft: ArticleDraft, archived: boolean): ArticleData {
  return {
    name: draft.name.trim(),
    sku: textOrNull(draft.sku),
    description: textOrNull(draft.description),
    unit: draft.unit.trim(),
    unit_price: draft.unitPrice,
    tax_rate: draft.taxRate,
    revenue_account: textOrNull(draft.revenueAccount),
    archived,
  }
}

/** Number of decimal places an amount from the API carries (at least `min`), so no digits are hidden when editing. */
export function fractionDigitsOf(value: string, min = 2): number {
  try {
    return Math.max(min, parseDecimal(value).scale)
  } catch {
    return min
  }
}
