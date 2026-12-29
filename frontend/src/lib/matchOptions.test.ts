import { describe, expect, it } from 'vitest'
import { matchOptions } from './matchOptions.ts'

const options = [
  '1200 Bank',
  '1571 Abziehbare Vorsteuer 7 %',
  '1576 Abziehbare Vorsteuer 19 %',
  '4120 Gehälter',
  '4930 Bürobedarf',
].map((label) => ({ value: label.slice(0, 4), label }))
const found = (search: string) => matchOptions(options, search).map((option) => option.value)

describe('matchOptions', () => {
  it('finds numbers by their start and names by any part', () => {
    expect(found('12')).toEqual(['1200'])
    expect(found('bedarf')).toEqual(['4930'])
    expect(found('')).toHaveLength(5)
    expect(found('gibt es nicht')).toEqual([])
  })

  it('needs every word and ignores case and umlauts', () => {
    expect(found('vorsteuer 19')).toEqual(['1576'])
    expect(found('BURO')).toEqual(['4930'])
    expect(found('Büro')).toEqual(['4930'])
  })

  it('lists options whose number starts with the search first', () => {
    const list = [
      { value: '8400', label: '8400 Erlöse 19 %' },
      { value: '1900', label: '1900 Privat' },
    ]
    expect(matchOptions(list, '19').map((option) => option.value)).toEqual(['1900', '8400'])
  })
})
