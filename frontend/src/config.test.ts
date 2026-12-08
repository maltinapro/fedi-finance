import { describe, expect, it } from 'vitest'
import { loadConfig, parseConfig } from './config.ts'

describe('parseConfig', () => {
  it('accepts a valid file and trims the trailing slash of the API URL', () => {
    expect(
      parseConfig({
        authority: 'https://id.example/realms/a',
        clientId: 'app',
        apiBaseUrl: 'https://api.example/',
      }),
    ).toEqual({
      authority: 'https://id.example/realms/a',
      clientId: 'app',
      apiBaseUrl: 'https://api.example',
    })
  })

  it('defaults the API URL to the origin of the app', () => {
    expect(parseConfig({ authority: 'x', clientId: 'y' }).apiBaseUrl).toBe('')
  })

  it('rejects missing or wrong fields', () => {
    expect(() => parseConfig(null)).toThrow()
    expect(() => parseConfig({ clientId: 'y' })).toThrow(/authority/)
    expect(() => parseConfig({ authority: 'x' })).toThrow(/clientId/)
    expect(() => parseConfig({ authority: 'x', clientId: 'y', apiBaseUrl: 3 })).toThrow(
      /apiBaseUrl/,
    )
  })
})

describe('loadConfig', () => {
  it('reads /config.json', async () => {
    const fetchFn = async () => new Response(JSON.stringify({ authority: 'a', clientId: 'b' }))
    expect(await loadConfig(fetchFn as typeof fetch)).toEqual({
      authority: 'a',
      clientId: 'b',
      apiBaseUrl: '',
    })
  })

  it('fails on an error status outside development', async () => {
    const fetchFn = async () => new Response('', { status: 500 })
    await expect(loadConfig(fetchFn as typeof fetch)).rejects.toThrow(/500/)
  })
})
