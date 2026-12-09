import { useCallback } from 'react'
import { useLocation, useNavigate } from 'react-router'
import { Snackbar } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'

/** Navigation state set by the wizard when the setup is completed. */
export const SETUP_COMPLETED_STATE = { notice: 'setupCompleted' } as const

/** Confirms the completed setup on the page the wizard navigated to. */
export function SetupCompletedSnackbar() {
  const { t } = useI18n()
  const location = useLocation()
  const navigate = useNavigate()
  const open =
    (location.state as { notice?: string } | null)?.notice === SETUP_COMPLETED_STATE.notice
  const close = useCallback(
    () => void navigate(location.pathname, { replace: true, state: null }),
    [navigate, location.pathname],
  )
  return (
    <Snackbar open={open} onClose={close}>
      {t('setup.completed')}
    </Snackbar>
  )
}
