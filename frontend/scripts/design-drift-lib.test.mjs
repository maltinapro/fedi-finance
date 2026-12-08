import { describe, expect, it } from 'vitest'
import {
  adapt,
  compare,
  isCopiedUpstreamFile,
  pinnedCommit,
  toLocalPath,
  toUpstreamPath,
} from './design-drift-lib.mjs'

describe('path mapping', () => {
  it('maps ui/ to components/ and back', () => {
    expect(toUpstreamPath('ui/Button.tsx')).toBe('components/Button.tsx')
    expect(toLocalPath('components/Button.tsx')).toBe('ui/Button.tsx')
    expect(toUpstreamPath('tokens.css')).toBe('tokens.css')
  })

  it('copies sources only', () => {
    expect(isCopiedUpstreamFile('tokens.css')).toBe(true)
    expect(isCopiedUpstreamFile('theme.test.mjs')).toBe(true)
    expect(isCopiedUpstreamFile('wordmark.css')).toBe(false)
    expect(isCopiedUpstreamFile('README.md')).toBe(false)
  })
})

describe('adapt', () => {
  it('applies the documented deviations', () => {
    expect(adapt('theme.ts', "const K = 'pdfcraft.theme'")).toBe("const K = 'fedifinance.theme'")
    expect(adapt('index.ts', "export { A } from './components/A'")).toBe(
      "export { A } from './ui/A'",
    )
    expect(adapt('ui.css', 'a { color: red }')).toBe('a { color: red }')
  })
})

describe('pinnedCommit', () => {
  it('reads the commit from the provenance table', () => {
    const sha = 'a'.repeat(40)
    expect(pinnedCommit(`| Gepinnter Commit | [\`${sha}\`](https://example.test) |`)).toBe(sha)
    expect(pinnedCommit('nothing')).toBeNull()
  })
})

describe('compare', () => {
  const pinned = new Map([
    ['a.css', 'a'],
    ['theme.ts', "'pdfcraft.theme'"],
  ])
  const local = new Map([
    ['UPSTREAM.md', 'note'],
    ['a.css', 'a'],
    ['theme.ts', "'fedifinance.theme'"],
  ])

  it('is clean for an unmodified copy of the pin', () => {
    expect(compare({ local, pinned, latest: pinned })).toEqual({
      localEdits: [],
      upstreamChanges: [],
    })
  })

  it('reports local edits and files that do not exist upstream', () => {
    const edited = new Map(local).set('a.css', 'changed').set('extra.css', 'x')
    expect(compare({ local: edited, pinned }).localEdits).toEqual([
      { path: 'a.css', kind: 'modified' },
      { path: 'extra.css', kind: 'not-upstream' },
    ])
  })

  it('reports upstream changes since the pin', () => {
    const latest = new Map([
      ['a.css', 'a2'],
      ['b.css', 'b'],
    ])
    expect(compare({ local, pinned, latest }).upstreamChanges).toEqual([
      { path: 'a.css', kind: 'changed' },
      { path: 'b.css', kind: 'added' },
      { path: 'theme.ts', kind: 'removed' },
    ])
  })
})
