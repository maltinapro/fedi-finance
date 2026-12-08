import type { ReactNode } from 'react'
import type { Company } from '../../api/masterdata.ts'
import { useAccess } from '../../auth/Access.tsx'
import { Button, Card } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import type { CompanyDraft } from '../masterdata/companyDraft.ts'
import {
  AddressFields,
  BankFields,
  BasicsFields,
  ContactFields,
  DirectorsFields,
  FeatureList,
  RegisterFields,
  requiredErrors,
  TaxIdFields,
  TaxProfileFields,
} from '../masterdata/companyFields.tsx'
import { CompanyImagesCard } from '../masterdata/CompanyImagesCard.tsx'
import { PdfcraftImportCard } from '../masterdata/PdfcraftImportCard.tsx'
import { needsRegister, SETUP_STEPS, type SetupStep } from './setupState.ts'
import { StepForm } from './StepForm.tsx'

interface StepProps {
  company: Company | null
  onSaved: (company: Company, advance: boolean) => void
  onBack: () => void
}

export function CompanyStep({ company, onSaved }: Omit<StepProps, 'onBack'>) {
  const { t } = useI18n()
  return (
    <StepForm
      company={company}
      validate={(draft) =>
        requiredErrors(draft, t('form.requiredError'), {
          basics: true,
          directors: needsRegister(draft.legalForm),
        })
      }
      onSaved={onSaved}
    >
      {(fields) => (
        <>
          <Card heading={t('company.section.basics')}>
            <p className="field-hint">{t('setup.company.text')}</p>
            <div className="form-grid">
              <BasicsFields {...fields} />
            </div>
          </Card>
          <Card heading={t('company.section.address')}>
            <div className="form-grid">
              <AddressFields {...fields} />
            </div>
          </Card>
          <Card heading={t('company.section.contact')}>
            <div className="form-grid">
              <ContactFields {...fields} />
            </div>
          </Card>
          {needsRegister(fields.draft.legalForm) && (
            <Card heading={t('setup.registerTitle')}>
              <p className="field-hint">{t('setup.registerHint')}</p>
              <div className="form-grid">
                <RegisterFields {...fields} />
              </div>
              <DirectorsFields {...fields} />
            </Card>
          )}
        </>
      )}
    </StepForm>
  )
}

function taxErrors(draft: CompanyDraft, message: string): Record<string, string> {
  const errors: Record<string, string> = {}
  if (draft.chartOfAccounts === '') errors['tax.chart_of_accounts'] = message
  if (draft.taxMode === 'regular' && draft.vatPeriod === '') errors['tax.vat_period'] = message
  return errors
}

export function TaxStep({ company, onSaved, onBack }: StepProps) {
  const { t } = useI18n()
  return (
    <StepForm
      company={company}
      validate={(draft) => taxErrors(draft, t('form.requiredError'))}
      onSaved={onSaved}
      onBack={onBack}
      stayLabel={t('setup.refreshPreview')}
    >
      {(fields) => (
        <>
          <Card heading={t('company.section.taxProfile')}>
            <p className="field-hint">{t('setup.tax.text')}</p>
            <div className="form-grid">
              <TaxProfileFields {...fields} required />
            </div>
            <FeatureList company={company} />
          </Card>
          <Card heading={t('setup.taxIds')}>
            <div className="form-grid">
              <TaxIdFields {...fields} />
            </div>
          </Card>
        </>
      )}
    </StepForm>
  )
}

export function BankStep({ company, onSaved, onBack, onSkip }: StepProps & { onSkip: () => void }) {
  const { t } = useI18n()
  return (
    <StepForm
      company={company}
      validate={(draft) => requiredErrors(draft, t('form.requiredError'), { banks: true })}
      onSaved={onSaved}
      onBack={onBack}
      extra={
        <Button variant="text" onClick={onSkip}>
          {t('setup.skip')}
        </Button>
      }
    >
      {(fields) => (
        <Card heading={t('company.section.banks')}>
          <p className="field-hint">{t('setup.bank.text')}</p>
          {fields.draft.bankAccounts.length === 0 && <p>{t('setup.bank.none')}</p>}
          <BankFields {...fields} />
        </Card>
      )}
    </StepForm>
  )
}

export function ImportStep({ onBack, onNext }: { onBack: () => void; onNext: () => void }) {
  const { t } = useI18n()
  const { can } = useAccess()
  return (
    <div className="setup-step">
      <p className="field-hint">{t('setup.import.text')}</p>
      {can('masterdata.write') ? (
        <PdfcraftImportCard />
      ) : (
        <Card>
          <p>{t('setup.import.noPermission')}</p>
        </Card>
      )}
      <div className="form-actions setup-actions">
        <Button variant="text" onClick={onBack}>
          {t('setup.back')}
        </Button>
        <span className="setup-actions-spacer" />
        <Button onClick={onNext}>{t('setup.next')}</Button>
      </div>
    </div>
  )
}

interface SummaryProps extends StepProps {
  company: Company
  onEdit: (step: number) => void
  /** A logo upload or removal stored a new company version. */
  onImageChanged: (company: Company) => void
}

export function SummaryStep({ company, onSaved, onBack, onEdit, onImageChanged }: SummaryProps) {
  const { t } = useI18n()
  const notSet = t('setup.summary.notSet')
  const text = (value: string | null | undefined) => (value ? value : notSet)
  const tax = company.tax ?? {}
  const taxMode = tax.tax_mode ?? 'regular'
  const address = [
    company.address.street,
    [company.address.postal_code, company.address.city].filter(Boolean).join(' '),
    company.address.country,
  ]
    .filter(Boolean)
    .join(', ')
  const banks = company.bank_accounts ?? []

  const section = (step: SetupStep, rows: [string, string][], after?: ReactNode) => {
    const name = t(`setup.step.${step}`)
    return (
      <Card heading={name}>
        <dl className="setup-summary">
          {rows.map(([label, value]) => (
            <div key={label}>
              <dt>{label}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        </dl>
        {after}
        <Button
          variant="text"
          label={t('setup.editStep', { step: name })}
          onClick={() => onEdit(SETUP_STEPS.indexOf(step))}
        >
          {t('action.edit')}
        </Button>
      </Card>
    )
  }

  return (
    <StepForm
      company={company}
      finalize={(draft) => ({ ...draft, onboardingCompleted: true })}
      onSaved={onSaved}
      onBack={onBack}
      submitLabel={t('setup.finish')}
    >
      {() => (
        <>
          <p className="field-hint">{t('setup.summary.text')}</p>
          {section('company', [
            [t('field.name'), company.name],
            [t('field.legalForm'), t(`legalForm.${company.legal_form}`)],
            [t('field.address'), text(address)],
            [t('field.email'), text(company.email)],
            [t('field.phone'), text(company.phone)],
            [t('field.website'), text(company.website)],
            ...(needsRegister(company.legal_form)
              ? ([
                  [t('field.registerCourt'), text(company.register_court)],
                  [t('field.registerNumber'), text(company.register_number)],
                  [t('field.managingDirectors'), text(company.managing_directors?.join(', '))],
                ] as [string, string][])
              : []),
          ])}
          {section(
            'tax',
            [
              [t('field.taxMode'), t(`taxMode.${taxMode}`)],
              [
                t('field.chartOfAccounts'),
                tax.chart_of_accounts ? t(`chart.${tax.chart_of_accounts}`) : notSet,
              ],
              ...(taxMode === 'regular'
                ? ([
                    [
                      t('field.vatPeriod'),
                      tax.vat_period ? t(`vatPeriod.${tax.vat_period}`) : notSet,
                    ],
                  ] as [string, string][])
                : []),
              [t('field.vatId'), text(company.vat_id)],
              [t('field.taxNumber'), text(company.tax_number)],
            ],
            <FeatureList company={company} />,
          )}
          {section('bank', [
            [
              t('field.bankAccounts'),
              banks.length > 0
                ? banks.map((bank) => bank.iban).join(', ')
                : t('setup.summary.banksNone'),
            ],
          ])}
          <CompanyImagesCard company={company} kinds={['logo']} onChanged={onImageChanged} />
        </>
      )}
    </StepForm>
  )
}
