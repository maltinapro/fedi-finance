// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fakeClient, problem, renderPage, type Reply } from '../../testing.tsx'
import { Accounting } from './Accounting.tsx'

const state = vi.hoisted(() => ({ client: null as unknown, permissions: [] as string[] }))
vi.mock('../../api/ApiProvider.tsx', () => ({ useApi: () => state.client }))
vi.mock('../../auth/Access.tsx', () => ({
  useAccess: () => ({ can: (...p: string[]) => p.some((x) => state.permissions.includes(x)) }),
  RequirePermission: ({ children }: { children: React.ReactNode }) => children,
}))

const meta = { created_by: 'user:1', created_at: '2026-12-01T10:00:00Z', updated_by: 'user:1' }
const account = (number: string, name: string) => ({
  ...meta,
  number,
  name,
  type: 'asset',
  chart: 'skr03',
  active: true,
  updated_at: '2026-12-01T10:00:00Z',
})
const accounts = [
  account('1200', 'Bank'),
  account('1576', 'Vorsteuer 19 %'),
  account('4920', 'Telefon'),
]

const posting = {
  id: 'p1',
  fiscal_year: 2026,
  period: 3,
  number: 7,
  booking_date: '2026-03-15',
  reference: 'ER-1',
  text: 'Mobilfunk März',
  counterparty: 'Telekom',
  rule_id: 'r1',
  rule_followed: true,
  created_by: 'user:1',
  created_at: '2026-03-15T10:00:00Z',
  lines: [
    { account: '4920', account_name: 'Telefon', side: 'debit', amount: '100.00' },
    { account: '1576', account_name: 'Vorsteuer 19 %', side: 'debit', amount: '19.00' },
    { account: '1200', account_name: 'Bank', side: 'credit', amount: '119.00' },
  ],
}

const rule = {
  id: 'r1',
  pattern: 'telekom',
  debit_account: '4920',
  debit_name: 'Telefon',
  credit_account: '1200',
  credit_name: 'Bank',
  origin: 'learned',
  status: 'proposed',
  support: 3,
  total: 3,
  applied: 0,
  corrected: 0,
  created_by: 'user:1',
  created_at: '2026-03-15T10:00:00Z',
}

const year = {
  year: 2026,
  start: '2026-01-01',
  end: '2026-12-31',
  periods: [{ period: 1, start: '2026-01-01', end: '2026-01-31' }],
}

let calls: { call: string; body?: unknown; params?: Record<string, unknown> }[] = []

interface Options {
  postings?: unknown[]
  fiscalYear?: Reply
  rules?: unknown[]
  match?: unknown
  create?: Reply
  approve?: Reply
  createRule?: Reply
}

function api({
  postings = [posting],
  fiscalYear = { body: year },
  rules = [rule],
  match = null,
  create = { status: 201, body: { ...posting, number: 8 } },
  approve = { body: { ...rule, status: 'active' } },
  createRule = { status: 201, body: { ...rule, origin: 'manual', status: 'active' } },
}: Options = {}) {
  const record =
    (call: string, reply: Reply) =>
    (o: { params?: Record<string, unknown>; body?: unknown }): Reply => {
      calls.push({ call, body: o.body, params: o.params })
      return reply
    }
  return fakeClient({
    'GET /api/v1/company': { body: { currency: 'EUR' } },
    'GET /api/v1/fiscal-year': record('year', fiscalYear),
    'GET /api/v1/postings': record('list', {
      body: { items: postings, total: postings.length, page: 1, per_page: 25 },
    }),
    'POST /api/v1/postings': record('post', create),
    'GET /api/v1/accounts': { body: { items: accounts, total: 3, page: 1, per_page: 100 } },
    'GET /api/v1/posting-rules': record('rules', {
      body: { items: rules, total: rules.length, page: 1, per_page: 25 },
    }),
    'GET /api/v1/posting-rules/match': record('match', { body: { rule: match } }),
    'POST /api/v1/posting-rules': record('createRule', createRule),
    'POST /api/v1/posting-rules/{id}/approve': record('approve', approve),
    'POST /api/v1/posting-rules/{id}/reject': record('reject', { body: rule }),
  })
}

const journal = () => renderPage(<Accounting />, { route: '/accounting?tab=journal' })
const rulesTab = () => renderPage(<Accounting />, { route: '/accounting?tab=rules' })
const posted = () => calls.filter((c) => c.call === 'post')
const change = (label: RegExp | string, value: string, index = 0) =>
  fireEvent.change(screen.getAllByLabelText(label)[index], { target: { value } })
/** Chooses an account the way people do it: type the number, press Enter. */
const pick = (label: RegExp | string, value: string, index = 0) => {
  change(label, value, index)
  fireEvent.keyDown(screen.getAllByLabelText(label)[index], { key: 'Enter' })
}
/** The account list is loaded: open it once and wait for the options. */
async function accountsLoaded(label: RegExp) {
  const input = screen.getAllByLabelText(label)[0]
  fireEvent.click(input)
  await screen.findByRole('option', { name: '1200 Bank' })
  fireEvent.keyDown(input, { key: 'Escape' })
}
const accountValues = () =>
  (screen.getAllByLabelText(/^Konto/) as HTMLInputElement[]).map((input) => input.value)

beforeEach(() => {
  calls = []
  state.permissions = ['bookings.read', 'bookings.write']
  state.client = api()
})
afterEach(cleanup)

async function openForm() {
  journal()
  fireEvent.click(await screen.findByText('Neue Buchung', { selector: 'button' }))
  await accountsLoaded(/^Konto/)
}

function fillLines() {
  change(/^Belegnummer/, 'ER-2')
  change(/^Buchungstext/, 'Mobilfunk')
  pick(/^Konto/, '4920', 0)
  pick(/^Konto/, '1200', 1)
  change(/^Betrag/, '119,00', 0)
  change(/^Betrag/, '119,00', 1)
}

describe('journal', () => {
  it('lists the postings with their lines and the applied rule', async () => {
    journal()
    expect(await screen.findByText('Mobilfunk März')).toBeTruthy()
    expect(screen.getByText('Nach Regel gebucht')).toBeTruthy()
    expect(screen.getByText(/Haben 1200 Bank/).textContent).toContain('119,00')
    expect(calls.find((c) => c.call === 'list')?.params).toEqual({
      query: { fiscal_year: 2026, period: undefined, page: 1, per_page: 25 },
    })
  })

  it('is read-only without bookings.write', async () => {
    state.permissions = ['bookings.read']
    journal()
    await screen.findByText('Mobilfunk März')
    expect(screen.queryByText('Neue Buchung')).toBeNull()
  })

  it('points to the setup while there is no company', async () => {
    state.client = api({ fiscalYear: problem(409) })
    journal()
    expect(await screen.findByText('Unternehmen noch nicht eingerichtet')).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Zur Einrichtung' }).getAttribute('href')).toBe(
      '/setup',
    )
  })

  it('rejects an unbalanced entry before sending it', async () => {
    await openForm()
    fillLines()
    change(/^Betrag/, '100,00', 1)
    fireEvent.click(screen.getByText('Buchen'))
    expect(await screen.findByText('Soll und Haben müssen gleich sein.')).toBeTruthy()
    expect(screen.getByText('Buchungszeilen: Soll und Haben müssen gleich sein.')).toBeTruthy()
    expect(screen.getByText(/Differenz 19,00/)).toBeTruthy()
    expect(posted()).toHaveLength(0)
  })

  it('posts a compound entry with exact amounts', async () => {
    await openForm()
    fillLines()
    fireEvent.click(screen.getByText('Zeile hinzufügen'))
    pick(/^Konto/, '1576', 2)
    change(/^Betrag/, '19,00', 2)
    change(/^Betrag/, '100,00', 0)
    fireEvent.change(screen.getByLabelText(/^Buchungsdatum/), { target: { value: '2026-03-15' } })
    fireEvent.click(screen.getByText('Buchen'))
    await waitFor(() => expect(posted()).toHaveLength(1))
    expect(posted()[0].body).toEqual({
      booking_date: '2026-03-15',
      reference: 'ER-2',
      text: 'Mobilfunk',
      counterparty: null,
      lines: [
        { account: '4920', side: 'debit', amount: '100.00' },
        { account: '1200', side: 'credit', amount: '119.00' },
        { account: '1576', side: 'debit', amount: '19.00' },
      ],
    })
    expect(await screen.findByText('Buchung 8/2026 gebucht.')).toBeTruthy()
  })

  it('takes over the accounts of the matching rule', async () => {
    state.client = api({ match: { ...rule, status: 'active' } })
    await openForm()
    change(/^Buchungstext/, 'Telekom Mobilfunk')
    fireEvent.click(await screen.findByText('Vorschlag übernehmen'))
    expect(accountValues()).toEqual(['4920 Telefon', '1200 Bank'])
    expect(await screen.findByText(/^Entspricht der Regel/)).toBeTruthy()
    expect(posted()).toHaveLength(0)
  })

  it('removes a line together with its errors after a failed validation', async () => {
    await openForm()
    fireEvent.click(screen.getByText('Zeile hinzufügen'))
    pick(/^Konto/, '4920', 0)
    pick(/^Konto/, '1576', 2)
    change(/^Betrag/, '119,00', 0)
    fireEvent.click(screen.getByText('Buchen'))
    expect(await screen.findByText(/^Zeile 2: Konto/)).toBeTruthy()
    expect(screen.getByText(/^Zeile 3: Betrag/)).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: /Zeile 2.*entfernen/i }))
    expect(accountValues()).toEqual(['4920 Telefon', '1576 Vorsteuer 19 %'])
    expect(screen.queryByText(/^Zeile 2: Konto/)).toBeNull()
    expect(screen.queryByText(/^Zeile 3/)).toBeNull()
    expect(screen.getByText(/^Zeile 2: Betrag/)).toBeTruthy()
    expect(document.activeElement?.getAttribute('data-field')).toBe('lines[1]')
  })

  it('removes the second of two lines and asks for the missing side', async () => {
    await openForm()
    fillLines()
    fireEvent.click(screen.getByRole('button', { name: /Zeile 2.*entfernen/i }))
    expect(accountValues()).toEqual(['4920 Telefon'])
    const last = screen.getByRole('button', { name: /Zeile 1.*entfernen/i })
    expect((last as HTMLButtonElement).disabled).toBe(true)
    fireEvent.click(screen.getByText('Buchen'))
    expect((await screen.findAllByText(/Soll- und eine Habenzeile/)).length).toBeGreaterThan(0)
    expect(posted()).toHaveLength(0)

    // The new line takes the side that is missing.
    fireEvent.click(screen.getByText('Zeile hinzufügen'))
    const sides = screen.getAllByLabelText(/^Seite/) as HTMLSelectElement[]
    expect(sides.map((s) => s.value)).toEqual(['debit', 'credit'])
  })

  it('shows field errors of the server at the line', async () => {
    state.client = api({ create: problem(422, { 'lines[0].account': 'Konto ist inaktiv' }) })
    await openForm()
    fillLines()
    fireEvent.click(screen.getByText('Buchen'))
    expect((await screen.findAllByText('Konto ist inaktiv')).length).toBeGreaterThan(0)
  })
})

describe('posting rules', () => {
  it('counts the open proposals in the tab and shows the evidence', async () => {
    rulesTab()
    expect(await screen.findByRole('tab', { name: 'Regeln (1 neu)' })).toBeTruthy()
    expect(await screen.findByText('3 von 3 Buchungen')).toBeTruthy()
  })

  it('approves a proposal', async () => {
    rulesTab()
    fireEvent.click(await screen.findByRole('button', { name: 'Freigeben: telekom' }))
    expect(await screen.findByText('Regel freigegeben.')).toBeTruthy()
    expect(calls.find((c) => c.call === 'approve')?.params).toEqual({ path: { id: 'r1' } })
  })

  it('explains a refused decision', async () => {
    state.client = api({ approve: problem(409) })
    rulesTab()
    fireEvent.click(await screen.findByRole('button', { name: 'Freigeben: telekom' }))
    expect(await screen.findByText(/inzwischen|inaktiv/)).toBeTruthy()
  })

  it('offers no decisions without bookings.write', async () => {
    state.permissions = ['bookings.read']
    rulesTab()
    await screen.findByText('3 von 3 Buchungen')
    expect(screen.queryByRole('button', { name: 'Freigeben: telekom' })).toBeNull()
    expect(screen.queryByText('Neue Regel')).toBeNull()
  })

  it('creates a manual rule with two different accounts', async () => {
    rulesTab()
    fireEvent.click(await screen.findByText('Neue Regel', { selector: 'button' }))
    await accountsLoaded(/^Sollkonto/)
    change(/^Muster/, 'Telekom')
    pick(/^Sollkonto/, '1200')
    pick(/^Habenkonto/, '1200')
    fireEvent.click(screen.getByText('Speichern'))
    expect(
      (await screen.findAllByText('Muss ein anderes Konto als das Sollkonto sein.')).length,
    ).toBeGreaterThan(0)
    pick(/^Sollkonto/, '4920')
    fireEvent.click(screen.getByText('Speichern'))
    await waitFor(() =>
      expect(calls.find((c) => c.call === 'createRule')?.body).toEqual({
        pattern: 'Telekom',
        debit_account: '4920',
        credit_account: '1200',
      }),
    )
  })
})
