// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { I18nProvider } from '../i18n/I18nProvider.tsx'
import { Pagination } from './Pagination.tsx'

afterEach(cleanup)

function renderPagination(page: number, total: number, onPage = vi.fn()) {
  render(
    <I18nProvider initial="de">
      <Pagination page={page} perPage={25} total={total} onPage={onPage} />
    </I18nProvider>,
  )
  return onPage
}

describe('Pagination', () => {
  it('renders nothing while everything fits on one page', () => {
    renderPagination(1, 25)
    expect(screen.queryByRole('navigation')).toBeNull()
  })

  it('shows the position and pages forward and back', () => {
    const onPage = renderPagination(2, 60)
    expect(screen.getByText('Seite 2 von 3 (60 Einträge)')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Weiter' }))
    expect(onPage).toHaveBeenCalledWith(3)
    fireEvent.click(screen.getByRole('button', { name: 'Zurück' }))
    expect(onPage).toHaveBeenCalledWith(1)
  })

  it('disables the buttons at the ends', () => {
    renderPagination(1, 60)
    expect((screen.getByRole('button', { name: 'Zurück' }) as HTMLButtonElement).disabled).toBe(
      true,
    )
    cleanup()
    renderPagination(3, 60)
    expect((screen.getByRole('button', { name: 'Weiter' }) as HTMLButtonElement).disabled).toBe(
      true,
    )
  })
})
