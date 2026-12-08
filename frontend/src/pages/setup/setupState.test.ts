// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from 'vitest'
import type { Company } from '../../api/masterdata.ts'
import {
  deferSetup,
  firstOpenStep,
  isSetupDeferred,
  needsRegister,
  needsSetup,
  SETUP_DEFERRED_KEY,
  SETUP_STEPS,
  taxProfileComplete,
} from './setupState.ts'

const withTax = (tax: Company['tax']) => ({ name: 'Acme', tax }) as Company

beforeEach(() => sessionStorage.clear())

describe('setup state', () => {
  it('needs the setup until onboarding_completed is true', () => {
    expect(needsSetup(null)).toBe(true)
    expect(needsSetup(withTax(undefined))).toBe(true)
    expect(needsSetup(withTax({ onboarding_completed: false }))).toBe(true)
    expect(needsSetup(withTax({ onboarding_completed: true }))).toBe(false)
  })

  it('checks the tax profile depending on the tax mode', () => {
    expect(taxProfileComplete(null)).toBe(false)
    expect(taxProfileComplete(withTax({ chart_of_accounts: 'skr03' }))).toBe(false)
    expect(taxProfileComplete(withTax({ chart_of_accounts: 'skr03', vat_period: 'monthly' }))).toBe(
      true,
    )
    expect(
      taxProfileComplete(withTax({ tax_mode: 'small_business', chart_of_accounts: 'skr04' })),
    ).toBe(true)
  })

  it('starts at the first incomplete mandatory step', () => {
    expect(SETUP_STEPS[firstOpenStep(null)]).toBe('company')
    expect(SETUP_STEPS[firstOpenStep(withTax({}))]).toBe('tax')
    expect(
      SETUP_STEPS[
        firstOpenStep(withTax({ tax_mode: 'small_business', chart_of_accounts: 'skr04' }))
      ],
    ).toBe('summary')
  })

  it('knows the legal forms with register details', () => {
    expect(needsRegister('gmbh')).toBe(true)
    expect(needsRegister('kg')).toBe(true)
    expect(needsRegister('freelancer')).toBe(false)
    expect(needsRegister('ev')).toBe(false)
  })

  it('remembers the deferral in the session storage', () => {
    expect(isSetupDeferred()).toBe(false)
    deferSetup()
    expect(sessionStorage.getItem(SETUP_DEFERRED_KEY)).toBe('1')
    expect(isSetupDeferred()).toBe(true)
  })
})
