import { Chip, StatusIcon } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'

export type DocumentStatus =
  'draft' | 'released' | 'booked' | 'cancelled' | 'sent' | 'delivered' | 'paid' | 'overdue'

type Tone = 'neutral' | 'info' | 'success' | 'warning' | 'error'

const TONES: Record<DocumentStatus, Tone> = {
  draft: 'neutral',
  released: 'info',
  booked: 'success',
  cancelled: 'neutral',
  sent: 'info',
  delivered: 'success',
  paid: 'success',
  overdue: 'error',
}

/** Status of a document or booking: text plus icon, never color alone. */
export function StatusChip({ status }: { status: DocumentStatus }) {
  const { t } = useI18n()
  const tone = TONES[status]
  const icon =
    tone === 'success' ? 'ok' : tone === 'error' || tone === 'warning' ? 'warning' : 'skipped'
  return (
    <Chip
      kind="status"
      className={`ui-chip-small ${tone === 'neutral' ? 'ui-chip-status-neutral' : `status-${tone}`}`}
    >
      <StatusIcon status={icon} />
      {t(`status.${status}`)}
    </Chip>
  )
}
