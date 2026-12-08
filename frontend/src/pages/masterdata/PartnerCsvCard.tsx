import { useQueryClient } from '@tanstack/react-query'
import { useApi } from '../../api/ApiProvider.tsx'
import { importPartnersCsv, type ImportReport } from '../../api/imports.ts'
import { Banner, Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { FileField } from '../../ui/FileField.tsx'
import { ImportReportView } from './ImportReportView.tsx'
import { useImportFlow } from './importFlow.ts'

/** E04-08: CSV import of partners with a dry-run preview per row; needs `masterdata.write`. */
export function PartnerCsvCard({ onClose }: { onClose: () => void }) {
  const { t } = useI18n()
  const api = useApi()
  const queryClient = useQueryClient()

  const flow = useImportFlow<string, ImportReport>({
    parse: (text) => text,
    invalidMessage: t('partners.csv.emptyFile'),
    run: (csv, dryRun) => importPartnersCsv(api, csv, dryRun),
    onDone: () => void queryClient.invalidateQueries({ queryKey: ['partners'] }),
  })
  const report = flow.preview ?? flow.done

  return (
    <Card heading={t('partners.csv.title')}>
      <p>{t('partners.csv.text')}</p>
      <FileField
        label={t('partners.csv.file')}
        name="partners_csv"
        accept=".csv,text/csv"
        error={flow.fileError ?? undefined}
        onFile={(file) => void flow.chooseFile(file)}
      />
      {flow.failure && <Banner tone="error">{flow.failure}</Banner>}
      <div className="form-actions">
        <Button variant="tonal" disabled={!flow.ready || flow.pending} onClick={flow.runPreview}>
          {t(flow.pending && !flow.preview ? 'import.previewing' : 'import.preview')}
        </Button>
        {flow.preview && (
          <Button disabled={flow.pending || flow.preview.created === 0} onClick={flow.confirm}>
            {t(flow.pending ? 'import.importing' : 'import.confirm')}
          </Button>
        )}
        <Button variant="text" onClick={onClose}>
          {t('action.back')}
        </Button>
      </div>
      {report && (
        <div aria-live="polite">
          <h3>{t(report.dry_run ? 'import.previewTitle' : 'import.doneTitle')}</h3>
          <ImportReportView report={report} caption={t('import.rows')} />
        </div>
      )}
    </Card>
  )
}
