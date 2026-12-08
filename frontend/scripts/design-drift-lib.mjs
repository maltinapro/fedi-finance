// Pure helpers of the design drift check (E03-10); the CLI is design-drift.mjs.

export const UPSTREAM_REPO = 'maltinapro/pdfcraft'
export const UPSTREAM_DIR = 'frontend/packages/design/src'
/** Files that exist only in FediFinance (provenance note). */
export const LOCAL_ONLY = new Set(['UPSTREAM.md'])
/** Upstream files that are deliberately not copied (see UPSTREAM.md). */
export const NOT_COPIED = new Set(['wordmark.css'])
/** Upstream files that are not part of the shipped source (package metadata). */
const NON_SOURCE = /^(README|CHANGELOG)\.md$|^package\.json$|^tsconfig/

/** `ui/Button.tsx` here is `components/Button.tsx` upstream. */
export function toUpstreamPath(local) {
  return local.startsWith('ui/') ? `components/${local.slice('ui/'.length)}` : local
}

export function toLocalPath(upstream) {
  return upstream.startsWith('components/')
    ? `ui/${upstream.slice('components/'.length)}`
    : upstream
}

/** The documented deviations of the copy (UPSTREAM.md), applied to upstream content before comparing. */
const ADAPTATIONS = {
  'index.ts': [
    [/^\/\/ Public API of @maltinapro\/pdfcraft-design:/m, '// Public API of the design system:'],
    [/import '@maltinapro\/pdfcraft-design\/tokens\.css'/, "import './design/tokens.css'"],
    [/from '\.\/components\//g, "from './ui/"],
  ],
  'theme.ts': [[/pdfcraft\.theme/g, 'fedifinance.theme']],
  'theme.test.mjs': [[/pdfcraft\.theme/g, 'fedifinance.theme']],
}

/** Upstream content as it should appear in the copy. */
export function adapt(localPath, upstreamContent) {
  return (ADAPTATIONS[localPath] ?? []).reduce(
    (text, [pattern, replacement]) => text.replace(pattern, replacement),
    upstreamContent,
  )
}

export function pinnedCommit(upstreamMd) {
  const match = /\|\s*Gepinnter Commit\s*\|[^|]*?`([0-9a-f]{40})`/.exec(upstreamMd)
  return match ? match[1] : null
}

/**
 * Compares the copy with upstream at the pinned commit and at a newer ref.
 * `local`, `pinned`, `latest`: Map of local path -> content (`pinned`/`latest` use local paths, unadapted).
 */
export function compare({ local, pinned, latest }) {
  const localEdits = []
  for (const [path, content] of local) {
    if (LOCAL_ONLY.has(path)) continue
    const upstream = pinned.get(path)
    if (upstream === undefined) localEdits.push({ path, kind: 'not-upstream' })
    else if (adapt(path, upstream) !== content) localEdits.push({ path, kind: 'modified' })
  }
  const upstreamChanges = []
  if (latest) {
    for (const [path, content] of latest) {
      const before = pinned.get(path)
      if (before === undefined) upstreamChanges.push({ path, kind: 'added' })
      else if (before !== content) upstreamChanges.push({ path, kind: 'changed' })
    }
    for (const path of pinned.keys()) {
      if (!latest.has(path)) upstreamChanges.push({ path, kind: 'removed' })
    }
  }
  return { localEdits, upstreamChanges }
}

/** Upstream paths (relative to the design source directory) that belong to the copy. */
export function isCopiedUpstreamFile(path) {
  if (NOT_COPIED.has(path) || NON_SOURCE.test(path)) return false
  return /\.(tsx?|css|mjs)$/.test(path)
}
