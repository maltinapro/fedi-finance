import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { readText } from '../../api/imports.ts'
import { useI18n } from '../../i18n/I18nProvider.tsx'
import { describeError } from './formSupport.ts'

interface Flow<Input, Report> {
  /** Turns the file content into the request input; `null` if the file cannot be used. */
  parse: (text: string) => Input | null
  /** Message for a file that `parse` rejects. */
  invalidMessage: string
  run: (input: Input, dryRun: boolean) => Promise<Report>
  onDone: (report: Report) => void
}

/**
 * Preview-then-confirm import: choosing a file reads it, `preview` runs the request with `dry_run` and keeps the
 * report, `confirm` repeats it for real. Choosing another file (or `reset`) drops the preview.
 */
export function useImportFlow<Input, Report>({
  parse,
  invalidMessage,
  run,
  onDone,
}: Flow<Input, Report>) {
  const { t } = useI18n()
  const [input, setInput] = useState<Input | null>(null)
  const [fileError, setFileError] = useState<string | null>(null)
  const [preview, setPreview] = useState<Report | null>(null)
  const [done, setDone] = useState<Report | null>(null)
  const [failure, setFailure] = useState<string | null>(null)

  const request = useMutation({
    mutationFn: ({ dryRun }: { dryRun: boolean }) => {
      if (input === null) throw new Error('no input')
      return run(input, dryRun)
    },
  })

  const reset = () => {
    setPreview(null)
    setDone(null)
    setFailure(null)
  }

  const chooseFile = async (file: File | null) => {
    reset()
    setInput(null)
    setFileError(null)
    if (file === null) return
    try {
      const text = await readText(file)
      const parsed = text.trim() === '' ? null : parse(text)
      if (parsed === null) setFileError(invalidMessage)
      else setInput(parsed)
    } catch (error) {
      setFileError(describeError(error, t))
    }
  }

  const submit = (dryRun: boolean) => {
    setFailure(null)
    request.mutate(
      { dryRun },
      {
        onSuccess: (report) => {
          if (dryRun) {
            setPreview(report)
            setDone(null)
          } else {
            setPreview(null)
            setDone(report)
            onDone(report)
          }
        },
        onError: (error) => setFailure(describeError(error, t)),
      },
    )
  }

  return {
    ready: input !== null,
    fileError,
    preview,
    done,
    failure,
    pending: request.isPending,
    chooseFile,
    reset,
    runPreview: () => submit(true),
    confirm: () => submit(false),
  }
}
