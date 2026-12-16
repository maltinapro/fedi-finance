import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useApi } from '../../api/ApiProvider.tsx'
import { ApiError } from '../../api/errors.ts'
import { decideLink, LINKS_KEY, type LinkDecision, type PartnerLink } from '../../api/federation.ts'
import { Button, Chip, Dialog } from '../../design'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import type { MessageKey } from '../../i18n/messages.ts'
import { describeError } from '../masterdata/formSupport.ts'

type Translate = (key: MessageKey, params?: Record<string, string | number>) => string

/** Failed link request: 502 = delivery failed (partner unreachable); 403/409 (blocklist, state) and 429 say why on their own. */
export function describeLinkError(error: unknown, t: Translate): string {
  if (error instanceof ApiError && error.status === 502) return t('error.partnerUnreachable')
  return describeError(error, t)
}

export function LinkStateChip({ link }: { link: PartnerLink }) {
  const { t } = useI18n()
  return <Chip kind="status">{t(`links.state.${link.state}`)}</Chip>
}

/** Accept, reject, withdraw and end for the links of the list and the detail view; the result is shown by the caller. */
export function useLinkDecision() {
  const { t } = useI18n()
  const api = useApi()
  const queryClient = useQueryClient()
  const [notice, setNotice] = useState<string | null>(null)
  const [failure, setFailure] = useState<string | null>(null)

  const mutation = useMutation({
    mutationFn: ({ link, decision }: { link: PartnerLink; decision: LinkDecision }) =>
      decideLink(api, link.domain, decision),
    onSuccess: (_, { link, decision }) => {
      void queryClient.invalidateQueries({ queryKey: LINKS_KEY })
      void queryClient.invalidateQueries({ queryKey: ['partners'] })
      const done =
        decision === 'remove' && link.state === 'requested'
          ? 'links.done.withdraw'
          : (`links.done.${decision}` as const)
      setFailure(null)
      setNotice(t(done, { domain: link.domain }))
    },
    onError: (error) => {
      setNotice(null)
      setFailure(describeLinkError(error, t))
    },
  })

  return {
    run: (link: PartnerLink, decision: LinkDecision) => mutation.mutate({ link, decision }),
    pending: mutation.isPending,
    notice,
    failure,
    clear: () => {
      setNotice(null)
      setFailure(null)
    },
    setNotice,
  }
}

export type LinkDecisionState = ReturnType<typeof useLinkDecision>

interface ActionsProps {
  link: PartnerLink
  decision: LinkDecisionState
  /** Opens the detail view; left out where it is shown already. */
  onOpen?: (link: PartnerLink) => void
}

/** The buttons that fit the state of a link; ending a link asks for confirmation first. */
export function LinkActions({ link, decision, onOpen }: ActionsProps) {
  const { t } = useI18n()
  const [confirming, setConfirming] = useState(false)
  const named = (key: MessageKey) => `${t(key)}: ${link.domain}`

  return (
    <div className="row-actions">
      {link.state === 'received' && (
        <>
          <Button
            variant="tonal"
            label={named('links.accept')}
            disabled={decision.pending}
            onClick={() => decision.run(link, 'accept')}
          >
            {t('links.accept')}
          </Button>
          <Button
            variant="text"
            label={named('links.reject')}
            disabled={decision.pending}
            onClick={() => decision.run(link, 'reject')}
          >
            {t('links.reject')}
          </Button>
        </>
      )}
      {link.state === 'requested' && (
        <Button
          variant="text"
          label={named('links.withdraw')}
          disabled={decision.pending}
          onClick={() => decision.run(link, 'remove')}
        >
          {t('links.withdraw')}
        </Button>
      )}
      {link.state === 'linked' && (
        <Button
          variant="text"
          label={named('links.end')}
          disabled={decision.pending}
          onClick={() => setConfirming(true)}
        >
          {t('links.end')}
        </Button>
      )}
      {onOpen && (
        <Button variant="text" label={named('links.details')} onClick={() => onOpen(link)}>
          {t('links.details')}
        </Button>
      )}
      {confirming && (
        <Dialog
          open
          title={t('links.confirm.title', { domain: link.domain })}
          onClose={() => setConfirming(false)}
        >
          <p>{t('links.confirm.text')}</p>
          <div className="form-actions">
            <Button
              variant="danger"
              disabled={decision.pending}
              onClick={() => {
                setConfirming(false)
                decision.run(link, 'remove')
              }}
            >
              {t('links.confirm.end')}
            </Button>
            <Button variant="text" onClick={() => setConfirming(false)}>
              {t('action.cancel')}
            </Button>
          </div>
        </Dialog>
      )}
    </div>
  )
}
