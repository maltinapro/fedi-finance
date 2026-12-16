import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import { exportPartnersCsv, saveBlob } from '../../api/imports.ts'
import { useAccess } from '../../auth/Access.tsx'
import {
  dataOf,
  listPartners,
  partnerHistory,
  savePartner,
  type Partner,
} from '../../api/masterdata.ts'
import { Button, Chip } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import type { Column } from '../../ui/DataTable.tsx'
import { describeError } from './formSupport.ts'
import { MasterdataTab } from './MasterdataTab.tsx'
import { PartnerCsvCard } from './PartnerCsvCard.tsx'
import { FederatedPartnerForm } from './FederatedPartnerForm.tsx'
import { PartnerForm } from './PartnerForm.tsx'

/**
 * Customers or suppliers (partners of the given kind; a partner can be both), or the partners that were added by
 * their domain (`federated`, E04-04); there, "add" asks for a domain instead of the data of a partner.
 */
export function PartnersTab({ kind }: { kind: 'customer' | 'supplier' | 'federated' }) {
  const { t } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const [importing, setImporting] = useState(false)
  const exportCsv = useMutation({
    mutationFn: () => exportPartnersCsv(api),
    onSuccess: (blob) => saveBlob('partners.csv', blob),
  })
  const federated = kind === 'federated'
  const role = federated ? undefined : kind
  const plural = federated ? 'federated' : kind === 'customer' ? 'customers' : 'suppliers'

  const columns: Column<Partner>[] = [
    { key: 'name', header: t('partners.col.name'), cell: (p) => p.name, sortValue: (p) => p.name },
    {
      key: 'number',
      header: t('partners.col.number'),
      cell: (p) => p.number ?? '–',
      sortValue: (p) => p.number ?? '',
    },
    {
      key: 'kind',
      header: t('partners.col.kind'),
      cell: (p) =>
        [p.customer && t('partners.kind.customer'), p.supplier && t('partners.kind.supplier')]
          .filter(Boolean)
          .join(', '),
    },
    {
      key: 'source',
      header: t('partners.col.source'),
      cell: (p) =>
        p.source === 'federated' ? (
          <Chip kind="status">{t('partners.source.federated')}</Chip>
        ) : (
          t('partners.source.local')
        ),
    },
    { key: 'email', header: t('partners.col.email'), cell: (p) => p.email ?? '–' },
    { key: 'city', header: t('partners.col.city'), cell: (p) => p.address?.city ?? '–' },
    {
      key: 'status',
      header: t('partners.col.status'),
      cell: (p) => <Chip kind="status">{t(p.archived ? 'list.archived' : 'list.active')}</Chip>,
    },
  ]

  if (importing) return <PartnerCsvCard onClose={() => setImporting(false)} />

  const toolbar = federated ? undefined : (
    <>
      {can('masterdata.write') && (
        <Button variant="tonal" onClick={() => setImporting(true)}>
          {t('partners.importCsv')}
        </Button>
      )}
      <Button variant="tonal" disabled={exportCsv.isPending} onClick={() => exportCsv.mutate()}>
        {t(exportCsv.isPending ? 'partners.exporting' : 'partners.exportCsv')}
      </Button>
      {exportCsv.isError && (
        <p className="field-error" role="alert">
          {describeError(exportCsv.error, t)}
        </p>
      )}
    </>
  )

  return (
    <MasterdataTab<Partner>
      name="partners"
      scope={kind}
      caption={t(`partners.caption.${plural}`)}
      searchLabel={t('partners.search')}
      createLabel={t(federated ? 'partners.federated.new' : 'partners.new')}
      toolbar={toolbar}
      itemName={(p) => p.name}
      columns={columns}
      fetchPage={(query, signal) =>
        listPartners(
          api,
          { ...query, kind: role, source: federated ? 'federated' : undefined },
          signal,
        )
      }
      fetchHistory={(id, signal) => partnerHistory(api, id, signal)}
      setArchived={(p, archived) => savePartner(api, p.id, { ...dataOf(p), archived })}
      renderForm={(props) =>
        federated && !props.item ? (
          <FederatedPartnerForm onSaved={props.onSaved} onCancel={props.onCancel} />
        ) : (
          <PartnerForm
            partner={props.item}
            defaultKind={
              role ?? (props.item?.supplier && !props.item.customer ? 'supplier' : 'customer')
            }
            {...props}
          />
        )
      }
    />
  )
}
