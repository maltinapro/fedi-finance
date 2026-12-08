import type { components } from './schema.d.ts'

export type Problem = components['schemas']['Problem']

/** The server answered with an error status; `problem` is the RFC 9457 body when there was one. */
export class ApiError extends Error {
  readonly status: number
  readonly problem: Problem | undefined

  constructor(status: number, problem?: Problem) {
    super(problem?.detail ?? problem?.title ?? `HTTP ${status}`)
    this.name = 'ApiError'
    this.status = status
    this.problem = problem
  }

  /** Field-level validation errors of the problem, by field name. */
  fieldErrors(): Record<string, string> {
    return Object.fromEntries((this.problem?.errors ?? []).map((e) => [e.field, e.message]))
  }
}

/** The request never got an answer (offline, DNS, server down). */
export class NetworkError extends Error {
  constructor(cause?: unknown) {
    super('Network error')
    this.name = 'NetworkError'
    this.cause = cause
  }
}

function isProblem(value: unknown): value is Problem {
  return (
    typeof value === 'object' &&
    value !== null &&
    typeof (value as Problem).title === 'string' &&
    typeof (value as Problem).status === 'number'
  )
}

/** Turns the result of an `openapi-fetch` call into its data, or throws an `ApiError`. */
export function unwrap<T>(result: { data?: T; error?: unknown; response: Response }): T {
  if (result.error !== undefined || result.data === undefined) {
    if (result.response.ok) {
      // 204 and other empty success bodies
      return undefined as T
    }
    throw new ApiError(result.response.status, isProblem(result.error) ? result.error : undefined)
  }
  return result.data
}
