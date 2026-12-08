// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { fakeClient, problem, renderPage } from '../../testing.tsx'
import { ArticleForm } from './ArticleForm.tsx'

const client = vi.hoisted(() => ({ current: null as unknown }))
vi.mock('../../api/ApiProvider.tsx', () => ({ useApi: () => client.current }))

afterEach(cleanup)

function renderForm() {
  const onSaved = vi.fn()
  renderPage(<ArticleForm article={null} readOnly={false} onSaved={onSaved} onCancel={() => {}} />)
  return onSaved
}

describe('ArticleForm', () => {
  it('sends amounts as decimal strings, never as numbers', async () => {
    const api = fakeClient({ 'POST /api/v1/articles': { status: 201, body: {} } })
    client.current = api
    const onSaved = renderForm()
    fireEvent.change(screen.getByLabelText(/^Name|^Bezeichnung/), { target: { value: 'Beratung' } })
    fireEvent.change(screen.getByLabelText(/^Einheit/), { target: { value: 'h' } })
    const price = screen.getByLabelText(/^Nettopreis/)
    fireEvent.change(price, { target: { value: '1.234,5' } })
    fireEvent.blur(price)
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    await waitFor(() => expect(onSaved).toHaveBeenCalled())
    expect(api.POST.mock.calls[0]?.[1]?.body).toEqual({
      name: 'Beratung',
      sku: null,
      description: null,
      unit: 'h',
      unit_price: '1234.5',
      tax_rate: '19',
      revenue_account: null,
      archived: false,
    })
  })

  it('shows server errors at the field', async () => {
    client.current = fakeClient({
      'POST /api/v1/articles': problem(422, { tax_rate: 'Steuersatz nicht erlaubt' }),
    })
    renderForm()
    fireEvent.change(screen.getByLabelText(/^Name|^Bezeichnung/), { target: { value: 'X' } })
    fireEvent.change(screen.getByLabelText(/^Einheit/), { target: { value: 'h' } })
    fireEvent.change(screen.getByLabelText(/^Nettopreis/), { target: { value: '1' } })
    fireEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    await waitFor(() =>
      expect(document.querySelector('[data-field="tax_rate"]')?.getAttribute('aria-invalid')).toBe(
        'true',
      ),
    )
    expect(screen.getAllByText('Steuersatz nicht erlaubt').length).toBeGreaterThan(0)
  })
})
