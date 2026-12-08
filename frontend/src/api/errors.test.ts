import { describe, expect, it } from 'vitest'
import { ApiError, unwrap } from './errors.ts'

const problem = {
  type: 'about:blank',
  title: 'Invalid',
  status: 422,
  detail: 'Check the fields',
  errors: [{ field: 'amount', message: 'must be positive' }],
}

describe('unwrap', () => {
  it('returns the data', () => {
    expect(unwrap({ data: { ok: true }, response: new Response() })).toEqual({ ok: true })
  })

  it('throws an ApiError with the problem and its field errors', () => {
    try {
      unwrap({ error: problem, response: new Response(null, { status: 422 }) })
      expect.unreachable()
    } catch (error) {
      expect(error).toBeInstanceOf(ApiError)
      const api = error as ApiError
      expect(api.status).toBe(422)
      expect(api.message).toBe('Check the fields')
      expect(api.fieldErrors()).toEqual({ amount: 'must be positive' })
    }
  })

  it('copes with an error body that is not a problem', () => {
    expect(() => unwrap({ error: 'oops', response: new Response(null, { status: 500 }) })).toThrow(
      'HTTP 500',
    )
  })

  it('accepts an empty success response', () => {
    expect(unwrap({ response: new Response(null, { status: 204 }) })).toBeUndefined()
  })
})
