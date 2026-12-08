import { RequirePermission } from '../auth/Access.tsx'
import type { Permission } from '../auth/permissions.ts'
import { EmptyState, type AppIconName } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import type { MessageKey } from '../i18n/messages.ts'

interface Props {
  permissions: Permission[]
  icon: AppIconName
  title: MessageKey
  emptyTitle: MessageKey
  emptyText: MessageKey
}

/** Page of a module that follows in a later epic: guarded by its permission, with an empty state. */
export function Placeholder({ permissions, icon, title, emptyTitle, emptyText }: Props) {
  const { t } = useI18n()
  return (
    <RequirePermission permissions={permissions}>
      <h1>{t(title)}</h1>
      <EmptyState icon={icon} title={t(emptyTitle)} text={t(emptyText)} />
    </RequirePermission>
  )
}
