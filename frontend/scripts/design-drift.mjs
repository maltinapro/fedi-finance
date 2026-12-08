// Design drift check (E03-10): compares src/design/ with the PDFCraft commit pinned in src/design/UPSTREAM.md and
// lists what changed upstream since then.
//
//   node scripts/design-drift.mjs [--ref main]
//
// Exit code 1 if the copy was edited locally (changes belong upstream first) or upstream has changed since the pin.
// Set GITHUB_TOKEN to avoid the GitHub API rate limit.
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { join, relative, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import {
  UPSTREAM_DIR,
  UPSTREAM_REPO,
  compare,
  isCopiedUpstreamFile,
  pinnedCommit,
  toLocalPath,
  toUpstreamPath,
} from './design-drift-lib.mjs'

const designDir = fileURLToPath(new URL('../src/design/', import.meta.url))

function walk(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    return statSync(path).isDirectory() ? walk(path) : [path]
  })
}

function readLocal() {
  return new Map(
    walk(designDir).map((file) => [
      relative(designDir, file).split(sep).join('/'),
      readFileSync(file, 'utf8'),
    ]),
  )
}

const headers = { 'User-Agent': 'fedifinance-design-drift' }
// The token only goes to the API (higher rate limit); file contents come from raw.githubusercontent.com without it.
const apiHeaders = process.env.GITHUB_TOKEN
  ? { ...headers, Authorization: ['Bearer', process.env.GITHUB_TOKEN].join(' ') }
  : headers

async function get(url, asJson) {
  const response = await fetch(url, {
    headers: url.startsWith('https://api.github.com/') ? apiHeaders : headers,
  })
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`)
  return asJson ? response.json() : response.text()
}

/** Files of the design source directory at a ref, keyed by local path. */
async function readUpstream(ref, localPaths) {
  const tree = await get(
    `https://api.github.com/repos/${UPSTREAM_REPO}/git/trees/${encodeURIComponent(ref)}?recursive=1`,
    true,
  ).catch(() => null)
  const fromTree = tree?.tree
    ?.filter((entry) => entry.type === 'blob' && entry.path.startsWith(`${UPSTREAM_DIR}/`))
    .map((entry) => entry.path.slice(UPSTREAM_DIR.length + 1))
    .filter(isCopiedUpstreamFile)
    .map(toLocalPath)
  if (!fromTree) {
    console.warn(`Could not list upstream files at ${ref}; comparing the files of the copy only.`)
  }
  const paths = new Set([...(fromTree ?? []), ...localPaths])
  const files = new Map()
  await Promise.all(
    [...paths].map(async (local) => {
      const url = `https://raw.githubusercontent.com/${UPSTREAM_REPO}/${ref}/${UPSTREAM_DIR}/${toUpstreamPath(local)}`
      const content = await get(url, false).catch(() => undefined)
      if (content !== undefined) files.set(local, content)
    }),
  )
  return files
}

const args = process.argv.slice(2)
const ref = args.includes('--ref') ? args[args.indexOf('--ref') + 1] : 'main'

const local = readLocal()
const pin = pinnedCommit(local.get('UPSTREAM.md') ?? '')
if (!pin) {
  console.error('No pinned commit found in src/design/UPSTREAM.md.')
  process.exit(2)
}
const localCopied = [...local.keys()].filter((path) => path !== 'UPSTREAM.md')

const [pinned, latest] = await Promise.all([
  readUpstream(pin, localCopied),
  readUpstream(ref, localCopied),
])
const { localEdits, upstreamChanges } = compare({ local, pinned, latest })

console.log(`Pinned commit: ${pin}`)
console.log(`Compared with: ${ref}`)
console.log(`\nLocal edits of the copy (belong upstream first): ${localEdits.length}`)
for (const { path, kind } of localEdits) console.log(`  ${kind.padEnd(12)} ${path}`)
console.log(`\nUpstream changes since the pin: ${upstreamChanges.length}`)
for (const { path, kind } of upstreamChanges) console.log(`  ${kind.padEnd(12)} ${path}`)
if (upstreamChanges.length > 0) {
  console.log(
    `\nTo update: copy the files, adapt them as listed in UPSTREAM.md, set the pinned commit and open a PR.`,
  )
}
process.exit(localEdits.length + upstreamChanges.length > 0 ? 1 : 0)
