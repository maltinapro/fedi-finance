import { useQuery } from '@tanstack/react-query'
import { useApi } from '../../api/ApiProvider.tsx'
import { getPartner } from '../../api/masterdata.ts'
import { useAccess } from '../../auth/Access.tsx'
import { Banner, Button } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { PartnerForm } from './PartnerForm.tsx'

/** One partner opened by id (`/partners?partner=<id>`, e.g. from a notification). */
export function PartnerDetail({ id, onClose }: { id: string; onClose: () => void }) {
  const { t } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const query = useQuery({
    queryKey: ['partners', 'detail', id],
    queryFn: ({ signal }) => getPartner(api, id, signal),
  })

  if (query.isPending) return <p>{t('list.loading')}</p>
  if (query.isError)
    return (
      <>
        <Banner tone="error">{t('partners.detail.failed')}</Banner>
        <Button variant="text" onClick={onClose}>
          {t('action.back')}
        </Button>
      </>
    )
  const partner = query.data
  return (
    <PartnerForm
      partner={partner}
      defaultKind={partner.customer ? 'customer' : 'supplier'}
      readOnly={!can('masterdata.write')}
      onSaved={onClose}
      onCancel={onClose}
    />
  )
}
