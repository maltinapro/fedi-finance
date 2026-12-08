// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { I18nProvider } from '../i18n/I18nProvider.tsx'
import { ErrorSummary } from './ErrorSummary.tsx'
import { TextField } from './TextField.tsx'

afterEach(cleanup)

describe('ErrorSummary', () => {
  it('renders nothing without problems', () => {
    const { container } = render(
      <I18nProvider initial="en">
        <ErrorSummary issues={[]} />
      </I18nProvider>,
    )
    expect(container.textContent).toBe('')
  })

  it('counts the problems and moves the focus to the field', () => {
    render(
      <I18nProvider initial="en">
        <ErrorSummary issues={[{ field: 'iban', label: 'IBAN', message: 'invalid' }]} />
        <TextField label="IBAN" name="iban" error="invalid" />
      </I18nProvider>,
    )
    expect(screen.getByText('Please check 1 entries')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'IBAN: invalid' }))
    expect(document.activeElement).toBe(screen.getByLabelText('IBAN'))
  })
})
