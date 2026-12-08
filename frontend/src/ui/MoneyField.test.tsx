// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, describe, expect, it } from 'vitest'
import { I18nProvider } from '../i18n/I18nProvider.tsx'
import { MoneyField } from './MoneyField.tsx'

afterEach(cleanup)

function Harness({ initial = '' }: { initial?: string }) {
  const [value, setValue] = useState(initial)
  return (
    <I18nProvider initial="de">
      <MoneyField label="Betrag" name="amount" value={value} onChange={setValue} />
      <output>{value}</output>
    </I18nProvider>
  )
}

describe('MoneyField', () => {
  it('shows the value in German notation', () => {
    render(<Harness initial="1234.5" />)
    expect((screen.getByLabelText('Betrag') as HTMLInputElement).value).toBe('1.234,50')
  })

  it('hands the canonical decimal string to the form', () => {
    render(<Harness />)
    const input = screen.getByLabelText('Betrag') as HTMLInputElement
    fireEvent.change(input, { target: { value: '1.234,56' } })
    expect(screen.getByRole('status').textContent).toBe('1234.56')
    fireEvent.blur(input)
    expect(input.value).toBe('1.234,56')
  })

  it('reports an invalid amount only after leaving the field', () => {
    render(<Harness />)
    const input = screen.getByLabelText('Betrag')
    fireEvent.change(input, { target: { value: '12,3x' } })
    expect(screen.queryByText('Ungültiger Betrag')).toBeNull()
    fireEvent.blur(input)
    expect(screen.getByText('Ungültiger Betrag')).toBeTruthy()
    expect(screen.getByRole('status').textContent).toBe('')
  })
})
