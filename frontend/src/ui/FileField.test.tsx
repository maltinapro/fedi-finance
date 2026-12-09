// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { I18nProvider } from '../i18n/I18nProvider.tsx'
import { FileField } from './FileField.tsx'

afterEach(cleanup)

const renderField = (props: Parameters<typeof FileField>[0]) =>
  render(
    <I18nProvider initial="de">
      <FileField {...props} />
    </I18nProvider>,
  )

describe('FileField', () => {
  it('keeps the native input labeled and shows the chosen file name', () => {
    const onFile = vi.fn()
    renderField({ label: 'CSV-Datei', name: 'csv', accept: '.csv', onFile })
    const input = screen.getByLabelText('CSV-Datei') as HTMLInputElement
    expect(input.type).toBe('file')
    expect(input.getAttribute('data-field')).toBe('csv')
    expect(screen.getByText('Datei auswählen')).toBeTruthy()
    expect(screen.getByText('Keine Datei ausgewählt')).toBeTruthy()

    const file = new File(['a;b'], 'partner.csv', { type: 'text/csv' })
    fireEvent.change(input, { target: { files: [file] } })
    expect(onFile).toHaveBeenCalledWith(file)
    expect(screen.getByText('partner.csv')).toBeTruthy()
    expect(screen.queryByText('Keine Datei ausgewählt')).toBeNull()
  })

  it('links the error and passes disabled through', () => {
    renderField({ label: 'Logo', name: 'logo', disabled: true, error: 'Zu groß', onFile: () => {} })
    const input = screen.getByLabelText('Logo') as HTMLInputElement
    expect(input.disabled).toBe(true)
    expect(input.getAttribute('aria-invalid')).toBe('true')
    expect(document.getElementById(input.getAttribute('aria-describedby')!)?.textContent).toBe(
      'Zu groß',
    )
  })
})
