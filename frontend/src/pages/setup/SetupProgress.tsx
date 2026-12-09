import { AppIcon } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { OPTIONAL_STEPS, SETUP_STEPS, type SetupStep } from './setupState.ts'

interface Props {
  current: number
  /** Furthest step that can be opened (the first incomplete mandatory step). */
  reachable: number
  done: (index: number) => boolean
  onSelect: (index: number) => void
}

/** Each step gets the colour of a PDFCraft editor zone (tokens `--zone-*`); the summary uses the primary colour. */
const STEP_ZONE: Record<SetupStep, string> = {
  company: 'sender',
  tax: 'recipient',
  bank: 'details',
  import: 'items',
  summary: 'primary',
}

/**
 * Stepper modelled on the PDFCraft editor (`Stepper.tsx`, MIT): coloured step circles joined by lines, labels below;
 * on narrow screens only the circles and "Schritt n von m".
 */
export function SetupProgress({ current, reachable, done, onSelect }: Props) {
  const { t } = useI18n()
  return (
    <nav className="setup-progress" aria-label={t('setup.progress')}>
      <p className="setup-progress-count">
        {t('setup.stepOf', { n: current + 1, total: SETUP_STEPS.length })}
        {': '}
        <strong>{t(`setup.step.${SETUP_STEPS[current] ?? 'company'}`)}</strong>
      </p>
      <ol>
        {SETUP_STEPS.map((step, index) => {
          const isDone = done(index)
          const state = index === current ? 'current' : isDone ? 'done' : 'open'
          return (
            <li
              key={step}
              className={`setup-progress-item setup-progress-${state} setup-zone-${STEP_ZONE[step]}`}
            >
              {index > 0 && (
                <span
                  className={`setup-progress-line${index <= reachable ? ' setup-progress-line-reached' : ''}`}
                  aria-hidden="true"
                />
              )}
              <button
                type="button"
                aria-current={index === current ? 'step' : undefined}
                disabled={index > reachable}
                onClick={() => onSelect(index)}
              >
                <span className="setup-progress-marker" aria-hidden="true">
                  {isDone && index !== current ? <AppIcon name="check" size={16} /> : index + 1}
                </span>
                <span className="setup-progress-label">
                  {t(`setup.step.${step}`)}
                  {OPTIONAL_STEPS.has(step) && (
                    <small className="setup-progress-optional"> {t('setup.optional')}</small>
                  )}
                  {isDone && <span className="sr-only">{` (${t('setup.stepDone')})`}</span>}
                </span>
              </button>
            </li>
          )
        })}
      </ol>
    </nav>
  )
}
