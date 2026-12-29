import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import {
  decideRule,
  listRules,
  RULE_STATUSES,
  RULES_KEY,
  type PostingRule,
  type RuleDecision,
  type RuleStatus,
} from '../../api/postings.ts'
import { useAccess } from '../../auth/Access.tsx'
import { Banner, Button, Chip, EmptyState, Snackbar } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import type { MessageKey } from '../../i18n/messages.ts'
import { DataTable, type Column } from '../../ui/DataTable.tsx'
import { HelpLink } from '../../ui/HelpLink.tsx'
import { Pagination } from '../../ui/Pagination.tsx'
import { SelectField } from '../../ui/SelectField.tsx'
import { describeDecisionError } from './postingErrors.ts'
import { RuleForm } from './RuleForm.tsx'

const PER_PAGE = 25

const DECIDED: Record<RuleDecision, MessageKey> = {
  approve: 'rules.approved',
  reject: 'rules.rejected',
  retire: 'rules.retired',
}

/**
 * The rules of the classification (E06-02): the rule engine runs only active rules (written by a person or approved);
 * the proposal model learns from corrections and only proposes. Decisions need `bookings.write`.
 */
export function RulesSection() {
  const { t, formatDateTime } = useI18n()
  const api = useApi()
  const { can } = useAccess()
  const canWrite = can('bookings.write')
  const queryClient = useQueryClient()
  const [creating, setCreating] = useState(false)
  const [status, setStatus] = useState<RuleStatus | ''>('')
  const [page, setPage] = useState(1)
  const [notice, setNotice] = useState<string | null>(null)

  const params = { status: status || undefined, page, per_page: PER_PAGE }
  const list = useQuery({
    queryKey: [...RULES_KEY, 'list', params],
    queryFn: ({ signal }) => listRules(api, params, signal),
    placeholderData: keepPreviousData,
    enabled: !creating,
  })

  const decide = useMutation({
    mutationFn: ({ rule, decision }: { rule: PostingRule; decision: RuleDecision }) =>
      decideRule(api, rule.id, decision),
    onSuccess: (_, { decision }) => setNotice(t(DECIDED[decision])),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: RULES_KEY }),
  })

  if (creating) {
    return (
      <RuleForm
        onCancel={() => setCreating(false)}
        onSaved={() => {
          void queryClient.invalidateQueries({ queryKey: RULES_KEY })
          setNotice(t('form.saved'))
          setCreating(false)
        }}
      />
    )
  }

  const actionButton = (rule: PostingRule, decision: RuleDecision, label: MessageKey) => (
    <Button
      variant="text"
      label={`${t(label)}: ${rule.pattern}`}
      disabled={decide.isPending}
      onClick={() => decide.mutate({ rule, decision })}
    >
      {t(label)}
    </Button>
  )

  const columns: Column<PostingRule>[] = [
    { key: 'pattern', header: t('field.pattern'), cell: (r) => <strong>{r.pattern}</strong> },
    {
      key: 'accounts',
      header: t('rules.col.accounts'),
      cell: (r) => (
        <ul className="journal-lines">
          <li>
            {t('journal.debit')} {r.debit_account} {r.debit_name}
          </li>
          <li>
            {t('journal.credit')} {r.credit_account} {r.credit_name}
          </li>
        </ul>
      ),
    },
    {
      key: 'origin',
      header: t('rules.col.origin'),
      cell: (r) => (
        <div>
          {t(`rules.origin.${r.origin}`)}
          {r.origin === 'learned' && (
            <span className="journal-detail">
              {t('rules.evidence', { support: r.support, total: r.total })}
            </span>
          )}
          {r.status === 'proposed' && r.replaces && (
            <span className="journal-detail">{t('rules.replaces')}</span>
          )}
        </div>
      ),
    },
    {
      key: 'status',
      header: t('partners.col.status'),
      cell: (r) => (
        <div>
          <Chip kind="status">{t(`rules.status.${r.status}`)}</Chip>
          {r.decided_at && <span className="journal-detail">{formatDateTime(r.decided_at)}</span>}
        </div>
      ),
    },
    {
      key: 'usage',
      header: t('rules.col.usage'),
      cell: (r) => t('rules.usage', { applied: r.applied, corrected: r.corrected }),
    },
    ...(canWrite
      ? [
          {
            key: 'actions',
            header: t('list.actions'),
            cell: (r: PostingRule) => (
              <div className="row-actions">
                {r.status === 'proposed' && actionButton(r, 'approve', 'rules.approve')}
                {r.status === 'proposed' && actionButton(r, 'reject', 'rules.reject')}
                {r.status === 'active' && actionButton(r, 'retire', 'rules.retire')}
              </div>
            ),
          },
        ]
      : []),
  ]

  return (
    <>
      <h2>{t('rules.title')}</h2>
      <p className="page-lead">
        {t('rules.lead')} <HelpLink topic="posting-rules" label={t('rules.title')} />
      </p>
      <p className="page-lead">
        {t('rules.learnedLead')}{' '}
        <HelpLink topic="learned-rules" label={t('rules.origin.learned')} />
      </p>
      <div className="list-tools">
        <SelectField
          label={t('partners.col.status')}
          name="rule-status"
          placeholder={t('rules.allStatuses')}
          options={RULE_STATUSES.map((value) => ({ value, label: t(`rules.status.${value}`) }))}
          value={status}
          onChange={(value) => {
            setStatus(value as RuleStatus | '')
            setPage(1)
          }}
        />
        {canWrite && <Button onClick={() => setCreating(true)}>{t('rules.new')}</Button>}
      </div>
      {decide.isError && <Banner tone="error">{describeDecisionError(decide.error, t)}</Banner>}
      {list.isPending ? (
        <EmptyState tone="loading" title={t('list.loading')} />
      ) : list.isError ? (
        <EmptyState tone="error" title={t('list.failedTitle')} text={t('list.failedText')}>
          <Button onClick={() => void list.refetch()}>{t('list.retry')}</Button>
        </EmptyState>
      ) : list.data.total === 0 ? (
        <EmptyState icon="articles" title={t('rules.empty')} text={t('rules.emptyText')} />
      ) : (
        <>
          <div className="rules-table">
            <DataTable
              caption={t('rules.caption')}
              columns={columns}
              rows={list.data.items}
              rowKey={(r) => r.id}
            />
          </div>
          <Pagination page={page} perPage={PER_PAGE} total={list.data.total} onPage={setPage} />
        </>
      )}
      <Snackbar open={notice !== null} onClose={() => setNotice(null)}>
        {notice}
      </Snackbar>
    </>
  )
}
