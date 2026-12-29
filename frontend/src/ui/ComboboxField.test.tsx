// @vitest-environment jsdom
import { cleanup, fireEvent, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { renderPage } from '../testing.tsx'
import { ComboboxField } from './ComboboxField.tsx'

const options = [
  { value: '1000', label: '1000 Kasse' },
  { value: '1200', label: '1200 Bank' },
  { value: '4210', label: '4210 Miete' },
]
const submitted = vi.fn()

function Form({ initial }: { initial: string }) {
  const [value, setValue] = useState(initial)
  return (
    <form onSubmit={submitted}>
      <ComboboxField
        label="Konto"
        name="account"
        options={options}
        value={value}
        onChange={setValue}
      />
      <p data-testid="value">{value}</p>
    </form>
  )
}

const input = () => screen.getByRole('combobox') as HTMLInputElement
const type = (value: string) => fireEvent.change(input(), { target: { value } })
const key = (name: string) => fireEvent.keyDown(input(), { key: name })
const labels = () => screen.queryAllByRole('option').map((option) => option.textContent)
const value = () => screen.getByTestId('value').textContent
const show = (initial = '') => renderPage(<Form initial={initial} />)

beforeEach(() => submitted.mockReset())
afterEach(cleanup)

describe('ComboboxField', () => {
  it('opens with all options and filters them while typing', () => {
    show('1200')
    expect(input().value).toBe('1200 Bank')
    expect(labels()).toEqual([])
    fireEvent.click(input())
    expect(labels()).toHaveLength(3)
    expect(screen.getByRole('option', { selected: true }).textContent).toBe('1200 Bank')
    type('miet')
    expect(labels()).toEqual(['4210 Miete'])
    fireEvent.click(screen.getByRole('option'))
    expect(value()).toBe('4210')
    expect(input().value).toBe('4210 Miete')
    expect(input().getAttribute('aria-expanded')).toBe('false')
  })

  it('can be used with the keyboard', () => {
    show()
    key('ArrowDown')
    key('ArrowDown')
    key('ArrowDown')
    const active = document.getElementById(input().getAttribute('aria-activedescendant') ?? '')
    expect(active?.textContent).toBe('1200 Bank')
    expect(key('Enter')).toBe(false)
    expect(value()).toBe('1200')
  })

  it('does not pick anything with Enter while nothing is searched', () => {
    show()
    fireEvent.click(input())
    key('Enter')
    type('12')
    type('')
    key('Enter')
    expect(value()).toBe('')
  })

  it('keeps the choice on Escape', () => {
    show('1200')
    type('miete')
    key('Escape')
    expect(value()).toBe('1200')
    expect(input().value).toBe('1200 Bank')
  })

  it('takes a complete number when leaving the field, but no unfinished search', () => {
    show('1200')
    type('4210')
    fireEvent.blur(input())
    expect(value()).toBe('4210')
    type('kas')
    fireEvent.blur(input())
    expect(value()).toBe('')
    expect(input().value).toBe('')
  })

  it('says when nothing matches', () => {
    show()
    type('xyz')
    expect(screen.getByText('Keine Treffer')).toBeTruthy()
    key('Enter')
    expect(value()).toBe('')
  })
})
