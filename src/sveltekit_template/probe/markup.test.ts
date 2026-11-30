// Records what the pinned Svelte compiler and svelte-check do to markup a capture can
// contain. Each `<id>.svelte` under the hazards directory has an `<id>.json` holding the
// input and its observed outcome; a Svelte upgrade that changes a rule fails the comparison.
//
//   bun test --cwd src/sveltekit_template                       compare
//   MOCHI_PROBE_RECORD=1 bun test --cwd src/sveltekit_template  re-record after a reviewed change
import { beforeAll, expect, test } from 'bun:test'
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { compile } from 'svelte/compiler'
import { render } from 'svelte/server'

const pkg = join(import.meta.dir, '..')
const hazards = join(pkg, '../../tests/fixtures/sveltekit-probe/hazards')
// Inside the package so compiled modules and svelte-check resolve the pinned `svelte`.
// svelte-check reports nothing for a workspace under node_modules, hence .svelte-kit.
const scratch = join(pkg, '.svelte-kit/mochi-probe')
const record = process.env.MOCHI_PROBE_RECORD === '1'
const ids = readdirSync(hazards)
  .filter((name) => name.endsWith('.svelte'))
  .map((name) => name.slice(0, -'.svelte'.length))
  .sort()

type Diagnostic = { line: number | null; code: string | number | null; message: string }

function compiled(source: string, filename: string, generate: 'server' | 'client' = 'server') {
  try {
    const { js, css, warnings } = compile(source, { generate, dev: false, filename })
    const found: Diagnostic[] = warnings.map(({ start, code, message }) => ({ line: start?.line ?? null, code, message }))
    return { outcome: { error: null as Diagnostic | null, warnings: found }, js: js.code, css: css?.code ?? null }
  } catch (error: any) {
    const failure: Diagnostic = { line: error.start?.line ?? null, code: error.code ?? null, message: error.message }
    return { outcome: { error: failure, warnings: [] as Diagnostic[] }, js: null, css: null }
  }
}

async function rendered(id: string, js: string | null) {
  if (js === null) return null
  const file = join(scratch, 'server', `${id}.js`)
  writeFileSync(file, js)
  try {
    const { head, body } = await render((await import(file)).default)
    return { head, body }
  } catch (error: any) {
    return { error: error.message as string }
  }
}

function matches(file: string, observed: unknown) {
  const snapshot = join(hazards, file)
  if (record) writeFileSync(snapshot, `${JSON.stringify(observed, null, 2)}\n`)
  expect(existsSync(snapshot) ? JSON.parse(readFileSync(snapshot, 'utf8')) : null).toEqual(observed)
}

// One svelte-check pass over every hazard under the scaffold's own tsconfig, grouped by
// file. svelte-check otherwise walks up to the scaffold's vite.config.ts and applies its
// warning filter, so the copy gets an empty config of its own.
const checks = new Map<string, Array<Diagnostic & { type: string; source: string | null }>>()

beforeAll(() => {
  rmSync(scratch, { recursive: true, force: true })
  mkdirSync(join(scratch, 'server'), { recursive: true })
  cpSync(hazards, join(scratch, 'check'), { recursive: true, filter: (path) => !path.endsWith('.json') })
  writeFileSync(join(scratch, 'check/svelte.config.js'), 'export default {}\n')
  writeFileSync(
    join(scratch, 'check/tsconfig.json'),
    JSON.stringify({ extends: '../../../tsconfig.json', include: ['*.svelte'], exclude: [] }),
  )
  // Entry files rather than the `.bin` shims, so both tools run under this Bun and not
  // under whatever `node` the shebang finds.
  const bun = (...args: string[]) => Bun.spawnSync([process.execPath, ...args], { cwd: pkg })
  // `$app/tsconfig`, which the scaffold's tsconfig extends, exists only after a sync.
  bun('node_modules/@sveltejs/kit/svelte-kit.js', 'sync')
  const run = bun(
    ...['node_modules/svelte-check/bin/svelte-check', '--workspace', join(scratch, 'check')],
    ...['--output', 'machine-verbose'],
  )
  const output = run.stdout.toString()
  // A svelte-check that never ran must not be recorded as "no diagnostics".
  if (!output.includes(' COMPLETED ')) throw new Error(`svelte-check did not complete:\n${output}${run.stderr}`)
  for (const line of output.split('\n')) {
    const json = line.slice(line.indexOf(' ') + 1)
    if (!json.startsWith('{')) continue
    const { type, filename, start, code, source, message } = JSON.parse(json)
    const id = filename.slice(0, -'.svelte'.length)
    const found = { type, source: source ?? null, line: start.line + 1, code: code ?? null, message }
    checks.set(id, [...(checks.get(id) ?? []), found])
  }
  // One svelte-check pass takes longer than the 5 s default on a busy machine.
}, 120_000)

test.each(ids)('%s', async (id) => {
  const source = readFileSync(join(hazards, `${id}.svelte`), 'utf8')
  const server = compiled(source, `${id}.svelte`)
  matches(`${id}.json`, {
    // The input is part of the snapshot, so an edited hazard fails until it is re-recorded.
    source,
    server: server.outcome,
    client: compiled(source, `${id}.svelte`, 'client').outcome,
    render: await rendered(id, server.js),
    css: server.css,
    check: checks.get(id) ?? [],
  })
})

// A snapshot whose hazard was deleted or renamed is otherwise never compared again.
test('no snapshot without a hazard', () => {
  const expected = new Set([...ids, 'nesting-matrix'].map((id) => `${id}.json`))
  const stale = readdirSync(hazards).filter((name) => name.endsWith('.json') && !expected.has(name))
  if (record) for (const name of stale) rmSync(join(hazards, name))
  else expect(stale).toEqual([])
})

// Every tag Svelte's HTML tree validation names, plus neutral controls, as parent and as
// child: which pairs the compiler rejects, directly and through a `<span>`.
const tags = [
  ...['a', 'address', 'article', 'aside', 'base', 'basefont', 'bgsound', 'blockquote', 'body', 'button', 'caption'],
  ...['col', 'colgroup', 'dd', 'div', 'dl', 'dt', 'fieldset', 'footer', 'form', 'frame', 'frameset', 'h1', 'h2'],
  ...['h3', 'h4', 'h5', 'h6', 'head', 'header', 'hgroup', 'hr', 'html', 'li', 'link', 'main', 'menu', 'meta', 'nav'],
  ...['noframes', 'noscript', 'ol', 'optgroup', 'option', 'p', 'pre', 'rp', 'rt', 'script', 'section', 'select'],
  ...['span', 'style', 'table', 'tbody', 'td', 'template', 'tfoot', 'th', 'thead', 'title', 'tr', 'ul'],
]
const voids = new Set(['base', 'basefont', 'bgsound', 'col', 'frame', 'hr', 'link', 'meta'])
// Their content is not markup, so they are children only.
const rawText = new Set(['script', 'style', 'title'])

test('nesting-matrix', () => {
  const element = (tag: string, inner = '') => (voids.has(tag) ? `<${tag} />` : `<${tag}>${inner}</${tag}>`)
  const rejected = (source: string) => compiled(source, 'pair.svelte').outcome.error?.code ?? null
  const pairs = (wrap: (child: string) => string) => {
    const rows: Record<string, Record<string, string>> = {}
    const parents = tags.filter((tag) => !voids.has(tag) && !rawText.has(tag))
    // A wrapper that is itself rejected, around the child or inside the parent, says
    // nothing about the pair.
    const children = tags.filter((tag) => rejected(wrap(element(tag))) === null)
    for (const parent of parents.filter((tag) => rejected(element(tag, wrap(''))) === null)) {
      for (const child of children) {
        const code = rejected(element(parent, wrap(element(child))))
        if (code !== null) (rows[parent] ??= {})[code] = [rows[parent][code], child].filter(Boolean).join(' ')
      }
    }
    return rows
  }
  matches('nesting-matrix.json', {
    tags,
    direct: pairs((child) => child),
    throughSpan: pairs((child) => `<span>${child}</span>`),
  })
})
