import { useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import { importPdfcraft, parseBackup, type Backup, type PdfcraftReport } from '../../api/imports.ts'
import { Banner, Button, Card, Snackbar } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { CheckboxField } from '../../ui/CheckboxField.tsx'
import { FileField } from '../../ui/FileField.tsx'
import { fieldLabel } from './formSupport.ts'
import { ImportReportView } from './ImportReportView.tsx'
import { useImportFlow } from './importFlow.ts'

/** Would the import write anything? (Checked before the confirm button is offered.) */
export function writesAnything(report: PdfcraftReport): boolean {
  return (
    report.company.outcome === 'created' ||
    report.company.outcome === 'updated' ||
    report.partners.created > 0 ||
    report.articles.created > 0
  )
}

/** E04-11: preview and import of a PDFCraft backup (`POST /api/v1/import/pdfcraft`); needs `masterdata.write`. */
export function PdfcraftImportCard() {
  const { t } = useI18n()
  const api = useApi()
  const queryClient = useQueryClient()
  const [overwrite, setOverwrite] = useState(false)
  const [notice, setNotice] = useState(false)

  const flow = useImportFlow<Backup, PdfcraftReport>({
    parse: parseBackup,
    invalidMessage: t('import.pdfcraft.invalid'),
    run: (backup, dryRun) =>
      importPdfcraft(api, { backup, dry_run: dryRun, overwrite_company: overwrite }),
    onDone: () => {
      for (const key of ['company', 'tenant', 'partners', 'articles'])
        void queryClient.invalidateQueries({ queryKey: [key] })
      setNotice(true)
    },
  })
  const report = flow.preview ?? flow.done

  return (
    <Card heading={t('import.pdfcraft.title')}>
      <p>{t('import.pdfcraft.text')}</p>
      <FileField
        label={t('import.pdfcraft.file')}
        name="pdfcraft_backup"
        accept=".json,application/json"
        error={flow.fileError ?? undefined}
        onFile={(file) => void flow.chooseFile(file)}
      />
      <CheckboxField
        label={t('import.pdfcraft.overwrite')}
        name="overwrite_company"
        checked={overwrite}
        onChange={(checked) => {
          setOverwrite(checked)
          flow.reset()
        }}
      />
      {flow.failure && <Banner tone="error">{flow.failure}</Banner>}
      <div className="form-actions">
        <Button variant="tonal" disabled={!flow.ready || flow.pending} onClick={flow.runPreview}>
          {t(flow.pending && !flow.preview ? 'import.previewing' : 'import.preview')}
        </Button>
        {flow.preview && (
          <Button disabled={flow.pending || !writesAnything(flow.preview)} onClick={flow.confirm}>
            {t(flow.pending ? 'import.importing' : 'import.confirm')}
          </Button>
        )}
      </div>
      {report && <PdfcraftReportView report={report} />}
      <Snackbar open={notice} onClose={() => setNotice(false)}>
        {t('import.done')}
      </Snackbar>
    </Card>
  )
}

function PdfcraftReportView({ report }: { report: PdfcraftReport }) {
  const { t } = useI18n()
  const { not_imported: skipped } = report
  const notImported = [
    skipped.documents > 0 && t('import.pdfcraft.documents', { n: skipped.documents }),
    skipped.archive_entries > 0 && t('import.pdfcraft.archive', { n: skipped.archive_entries }),
    skipped.images && t('import.pdfcraft.images'),
  ].filter(Boolean)

  return (
    <div className="import-report" aria-live="polite">
      <h3>{t(report.dry_run ? 'import.previewTitle' : 'import.doneTitle')}</h3>
      <h4>{t('import.pdfcraft.company')}</h4>
      <p>{t(`import.outcome.${report.company.outcome}`)}</p>
      {report.company.errors.length > 0 && (
        <ul className="plain-list">
          {report.company.errors.map((error) => (
            <li key={error.field}>{`${fieldLabel(error.field, t)}: ${error.message}`}</li>
          ))}
        </ul>
      )}
      <h4>{t('import.pdfcraft.partners')}</h4>
      <ImportReportView
        report={report.partners}
        caption={t('import.pdfcraft.partners')}
        problemsOnly
      />
      <h4>{t('import.pdfcraft.articles')}</h4>
      <ImportReportView
        report={report.articles}
        caption={t('import.pdfcraft.articles')}
        problemsOnly
      />
      <h4>{t('import.pdfcraft.notImported')}</h4>
      <p>{notImported.length > 0 ? notImported.join(', ') : t('import.pdfcraft.nothing')}</p>
    </div>
  )
}
