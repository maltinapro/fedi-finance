// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, describe, expect, it } from 'vitest'
import { Tabs } from './Tabs.tsx'

afterEach(cleanup)

const TABS = [
  { id: 'a', label: 'Eins' },
  { id: 'b', label: 'Zwei' },
  { id: 'c', label: 'Drei' },
] as const

function Harness() {
  const [selected, setSelected] = useState<'a' | 'b' | 'c'>('a')
  return (
    <Tabs label="Bereiche" tabs={TABS} selected={selected} onSelect={setSelected}>
      <p>Inhalt {selected}</p>
    </Tabs>
  )
}

describe('Tabs', () => {
  it('marks the selected tab and shows its panel', () => {
    render(<Harness />)
    expect(screen.getByRole('tab', { name: 'Eins' }).getAttribute('aria-selected')).toBe('true')
    expect(screen.getByRole('tabpanel').textContent).toBe('Inhalt a')
    expect(screen.getByRole('tablist', { name: 'Bereiche' })).toBeTruthy()
  })

  it('selects a tab by click', () => {
    render(<Harness />)
    fireEvent.click(screen.getByRole('tab', { name: 'Zwei' }))
    expect(screen.getByRole('tabpanel').textContent).toBe('Inhalt b')
    expect(screen.getByRole('tab', { name: 'Eins' }).getAttribute('tabindex')).toBe('-1')
  })

  it('moves with the arrow keys, wraps around and supports Home and End', () => {
    render(<Harness />)
    fireEvent.keyDown(screen.getByRole('tab', { name: 'Eins' }), { key: 'ArrowLeft' })
    expect(screen.getByRole('tabpanel').textContent).toBe('Inhalt c')
    fireEvent.keyDown(screen.getByRole('tab', { name: 'Drei' }), { key: 'ArrowRight' })
    expect(screen.getByRole('tabpanel').textContent).toBe('Inhalt a')
    fireEvent.keyDown(screen.getByRole('tab', { name: 'Eins' }), { key: 'End' })
    expect(screen.getByRole('tabpanel').textContent).toBe('Inhalt c')
    fireEvent.keyDown(screen.getByRole('tab', { name: 'Drei' }), { key: 'Home' })
    expect(screen.getByRole('tabpanel').textContent).toBe('Inhalt a')
  })
})
