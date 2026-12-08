// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { I18nProvider } from '../i18n/I18nProvider.tsx'
import { TextField } from './TextField.tsx'

afterEach(cleanup)

const renderField = (props: Parameters<typeof TextField>[0]) =>
  render(
    <I18nProvider initial="de">
      <TextField {...props} />
    </I18nProvider>,
  )

describe('TextField', () => {
  it('labels the input and marks required fields', () => {
    renderField({ label: 'Name', name: 'name', required: true })
    const input = screen.getByLabelText(/Name/)
    expect(input.getAttribute('data-field')).toBe('name')
    expect(screen.getByText('(Pflichtfeld)')).toBeTruthy()
    expect(input.getAttribute('aria-invalid')).toBeNull()
  })

  it('links hint and error to the input', () => {
    renderField({ label: 'Name', name: 'name', hint: 'Full name', error: 'Too short' })
    const input = screen.getByLabelText('Name')
    expect(input.getAttribute('aria-invalid')).toBe('true')
    const described = input.getAttribute('aria-describedby')!.split(' ')
    expect(described.map((id) => document.getElementById(id)?.textContent)).toEqual([
      'Full name',
      'Too short',
    ])
  })
})
