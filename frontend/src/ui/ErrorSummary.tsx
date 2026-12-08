import { Banner } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'

export interface FieldIssue {
  /** `name` of the field (`data-field` of the input) the message belongs to. */
  field: string
  /** Visible label of the field. */
  label: string
  message: string
}

export function focusField(field: string, root: ParentNode = document) {
  root.querySelector<HTMLElement>(`[data-field="${CSS.escape(field)}"]`)?.focus()
}

/** Banner above a form that lists all problems; each entry jumps to its field. Renders nothing without problems. */
export function ErrorSummary({ issues }: { issues: readonly FieldIssue[] }) {
  const { t } = useI18n()
  if (issues.length === 0) return null
  return (
    <Banner tone="error">
      <strong>{t('form.errorSummary', { count: issues.length })}</strong>
      <ul className="error-summary">
        {issues.map((issue) => (
          <li key={issue.field}>
            <button
              type="button"
              title={t('form.jumpToField')}
              onClick={() => focusField(issue.field)}
            >
              {issue.label}: {issue.message}
            </button>
          </li>
        ))}
      </ul>
    </Banner>
  )
}
