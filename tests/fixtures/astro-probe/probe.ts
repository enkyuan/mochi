// Opt-in probe of the Astro template tuple (src/astro_template). Nothing in `cargo test` or
// `bun test` runs it: it installs from the npm registry and, for two phases, needs a loopback
// port and a Chromium binary. Run it outside a filesystem sandbox: inside one, `bun --bun astro`
// silently runs under the `node` on PATH (row `runtime.bun` then differs and says so).
//
//   bun tests/fixtures/astro-probe/probe.ts [--work <dir>] [--only <phase,...>] [--update]
//
// It copies the template files and `project/` into a work directory (default
// `.mochi/astro-probe`, git-ignored), runs the phases below, and compares what it observed with
// `expected.json`. Observations accumulate in `<work>/observed.json`, so the two phases that need
// more than the default sandbox (`preview`, `browser`) can be run as separate commands.
//
// Exit status: 0 every row observed and equal; 1 a command failed, a row differs, or a row has
// no decision; 2 nothing differs but some rows were not observed (their phase did not run).
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { join, relative, resolve } from 'node:path'

const here = import.meta.dir
const repo = resolve(here, '../../..')
const template = join(repo, 'src/astro_template')
const TEMPLATE_FILES = ['package.json', 'bun.lock', 'astro.config.mjs', 'tsconfig.json', '.bun-version']
const PHASES = ['setup', 'clean', 'node', 'variants', 'check-rows', 'scale', 'preview', 'browser'] as const
type Phase = (typeof PHASES)[number]
const FORMATS = ['directory', 'file', 'preserve'] as const
// The builds the preview phase serves: each `build.format` with the default `trailingSlash`
// ('ignore'), then the two other settings, each with the format whose file shape it matches.
const SERVED: { id: string; env: Record<string, string> }[] = [
  ...FORMATS.map((format) => ({ id: format as string, env: { PROBE_FORMAT: format as string } })),
  { id: 'slash-always', env: { PROBE_FORMAT: 'directory', PROBE_SLASH: 'always' } },
  { id: 'slash-never', env: { PROBE_FORMAT: 'file', PROBE_SLASH: 'never' } },
]

const argv = process.argv.slice(2)
const flag = (name: string) => {
  const at = argv.indexOf(name)
  return at >= 0 ? argv[at + 1] : undefined
}
const work = resolve(flag('--work') ?? join(repo, '.mochi/astro-probe'))
const only = (flag('--only')?.split(',') ?? PHASES.filter((p) => p !== 'preview' && p !== 'browser')) as Phase[]
for (const p of only) if (!PHASES.includes(p)) throw new Error(`unknown phase ${p}; phases: ${PHASES.join(', ')}`)
const update = argv.includes('--update')
const env = { ...process.env, ASTRO_TELEMETRY_DISABLED: '1' }

type Json = null | boolean | number | string | Json[] | { [key: string]: Json }
const observedPath = join(work, 'observed.json')
const store: { rows: Record<string, Json>; measurements: Record<string, Json>; ran: string[] } = existsSync(observedPath)
  ? JSON.parse(readFileSync(observedPath, 'utf8'))
  : { rows: {}, measurements: {}, ran: [] }
const row = (id: string, value: Json) => {
  store.rows[id] = value
}
const failures: string[] = []

const stripAnsi = (s: string) => s.replace(/\x1b\[[0-9;]*m/g, '')
function run(cmd: string[], extra: Record<string, string> = {}) {
  const started = performance.now()
  const p = Bun.spawnSync(cmd, { cwd: work, env: { ...env, ...extra }, stdout: 'pipe', stderr: 'pipe' })
  const out = stripAnsi(p.stdout.toString() + p.stderr.toString())
  // Peak resident set size of the reaped child, in bytes (checked against buffers of a known
  // size). `/usr/bin/time -l` is not used: it needs the `kern.clockrate` sysctl, which a
  // sandboxed run is denied. A process the child starts and does not wait for is not counted.
  const peakRssMb = p.resourceUsage ? Math.round(p.resourceUsage.maxRSS / 1048576) : null
  return { code: p.exitCode, out, ms: Math.round(performance.now() - started), peakRssMb }
}
/** A command every later row depends on: a non-zero exit fails the probe and is shown. */
function must(label: string, cmd: string[], extra: Record<string, string> = {}) {
  const r = run(cmd, extra)
  console.log(`${r.code === 0 ? 'ok  ' : 'FAIL'} ${label} (${cmd.join(' ')}) exit=${r.code} ${r.ms}ms`)
  if (r.code !== 0) {
    failures.push(`${label}: exit ${r.code}`)
    console.log(r.out.split('\n').slice(-30).join('\n'))
  }
  return r
}
const astro = (...args: string[]) => ['bun', '--bun', 'astro', ...args]
const read = (...parts: string[]) => readFileSync(join(work, ...parts), 'utf8')
function files(dir: string, base = dir): string[] {
  if (!existsSync(dir)) return []
  return readdirSync(dir)
    .flatMap((name) => {
      const path = join(dir, name)
      return statSync(path).isDirectory() ? files(path, base) : [relative(base, path)]
    })
    .sort()
}
/** The bytes between a `<section data-probe="id">` and its end tag. Probe sections never nest. */
function section(html: string, id: string): string | null {
  const at = html.indexOf(`<section data-probe="${id}"`)
  if (at < 0) return null
  const start = html.indexOf('>', at) + 1
  return html.slice(start, html.indexOf('</section>', start))
}
/** Elements matching a selector, with their attributes, read by Bun's HTML tokenizer. */
function elements(html: string, selector: string): { tag: string; attrs: Record<string, string> }[] {
  const found: { tag: string; attrs: Record<string, string> }[] = []
  new HTMLRewriter()
    .on(selector, {
      element(el) {
        found.push({ tag: el.tagName, attrs: Object.fromEntries(el.attributes) })
      },
    })
    .transform(html)
  return found
}
const ids = (html: string, prefix: string) => elements(html, 'section[data-probe]').map((e) => e.attrs['data-probe']).filter((id) => id.startsWith(prefix))

function setup() {
  mkdirSync(work, { recursive: true })
  // Sources and build outputs are replaced; `node_modules` is kept so a rerun installs nothing.
  for (const name of readdirSync(work)) {
    if (name === 'src' || name === 'public' || name.startsWith('dist')) rmSync(join(work, name), { recursive: true, force: true })
  }
  store.rows = {}
  store.measurements = {}
  store.ran = []
  for (const name of TEMPLATE_FILES) cpSync(join(template, name), join(work, name))
  cpSync(join(here, 'project'), work, { recursive: true })
  cpSync(join(here, 'probe.config.mjs'), join(work, 'probe.config.mjs'))
  cpSync(join(here, 'tsconfig.strict.json'), join(work, 'tsconfig.strict.json'))
  const install = must('frozen install', ['bun', 'install', '--frozen-lockfile'])
  // The lockfile the install used is the committed one: a frozen install never rewrites it.
  row('runtime.frozen-install', { exit: install.code, lockfileUnchanged: read('bun.lock') === readFileSync(join(template, 'bun.lock'), 'utf8') })
  if (install.code !== 0) return
  // What the lockfile resolved, read from the installed packages rather than from the manifest.
  const installed = (name: string) => JSON.parse(read('node_modules', name, 'package.json'))
  const manifest = JSON.parse(read('package.json'))
  const pins: Record<string, string> = { ...manifest.dependencies, ...manifest.devDependencies }
  row('runtime.installed', {
    pinsInstalledExactly: Object.entries(pins).every(([name, version]) => installed(name).version === version),
    astroDeclares: { node: installed('astro').engines.node, vite: installed('astro').dependencies.vite, typescript: installed('@astrojs/check').peerDependencies.typescript },
    vite: installed('vite').version,
  })
}

/** Rows of one page grouped by the middle of their section id: `text-amp-raw` is variant `raw` of group `text.amp`. */
function grouped(values: Record<string, Json>): Record<string, Record<string, Json>> {
  const groups: Record<string, Record<string, Json>> = {}
  for (const [id, value] of Object.entries(values)) {
    const [kind, ...rest] = id.split('-')
    const variant = rest.pop()!
    ;(groups[`${kind}.${rest.join('-')}`] ??= {})[variant] = value
  }
  return groups
}
/** The runtime that loaded the Astro config, printed by `probe.config.mjs`. */
const configLoadedBy = (out: string) => out.match(/^probe-runtime: (.*)$/m)?.[1] ?? null
/** The runtime that rendered the pages, written into `/pay` by its frontmatter. */
const builtBy = (dist: string) => {
  const page = existsSync(join(work, dist, 'pay/index.html')) ? read(dist, 'pay/index.html') : ''
  const at = page.indexOf('<p data-probe="runtime">')
  return at < 0 ? null : page.slice(at + 24, page.indexOf('</p>', at))
}

/** Each whitespace case of the built page, as the bytes inside its element, from the Astro template and from the same lines as TSX. */
function whitespaceCases(dist: string) {
  const ws = read(dist, 'whitespace/index.html')
  const tags = Object.fromEntries(elements(ws, 'div[data-ws="astro"] > [data-case]').map((e) => [e.attrs['data-case'], e.tag]))
  const inner = (side: string, name: string) => {
    const open = ws.indexOf(`data-case="${name}"`, ws.indexOf(`<div data-ws="${side}">`))
    const start = ws.indexOf('>', open) + 1
    return ws.slice(start, ws.indexOf(`</${tags[name]}>`, start))
  }
  const cases = (verbatim: boolean) =>
    Object.fromEntries(
      Object.keys(tags)
        .filter((name) => (tags[name] !== 'p') === verbatim)
        .map((name) => [name, { astro: inner('astro', name), reactInAstro: inner('react', name) }]),
    )
  return { jsx: cases(false), verbatim: cases(true) }
}

function clean() {
  const check = must('check (template script, Bun runtime)', ['bun', 'run', 'check'])
  const build = must('build (template script, Bun runtime)', ['bun', 'run', 'build'])
  const result = (out: string) => {
    const m = out.match(/Result \((\d+) files?\):\s*- (\d+) errors?\s*- (\d+) warnings?\s*- (\d+) hints?/)
    return m ? { files: Number(m[1]), errors: Number(m[2]), warnings: Number(m[3]), hints: Number(m[4]) } : null
  }
  const strict = run(astro('check', '--config', 'probe.config.mjs', '--tsconfig', 'tsconfig.strict.json'))
  // `bun --bun` runs a `#!/usr/bin/env node` script under Bun by putting a `node` that is Bun
  // first on PATH. Where it cannot do that (a sandbox that denies Bun's shim directory) the
  // script runs under the real `node` and nothing says so: the two fields below are the proof.
  const runtime = { check: check.code, build: build.code, configLoadedBy: configLoadedBy(strict.out), pagesRenderedBy: builtBy('dist') }
  row('runtime.bun', runtime)
  if (build.code === 0 && !runtime.pagesRenderedBy?.startsWith('bun ')) {
    console.log(`FAIL \`bun --bun astro\` ran under ${runtime.pagesRenderedBy}, not Bun: rerun where Bun can install its node shim (outside a filesystem sandbox)`)
  }
  row('types.generated-files', {
    result: result(check.out),
    // Diagnostics of any severity in the three generated kinds of file.
    diagnostics: check.out
      .split('\n')
      .filter((l) => /^src\/(components|data)\//.test(l))
      .map((l) => l.replace(/:\d+:\d+ - /, ' - ')),
  })
  row('types.tsconfig-strict', { exit: strict.code, result: result(strict.out) })
  if (build.code !== 0) return

  const compiler = read('dist/compiler/index.html')
  row('compiler.self-closing', Object.fromEntries(ids(compiler, 'sc-').map((id) => [id.slice(3), section(compiler, id)])))
  for (const id of ids(compiler, 'slot-')) row(`compiler.${id}`, section(compiler, id))
  row('compiler.attr-xlink', section(compiler, 'attr-xlink'))
  row('compiler.attr-spread-directive', {
    html: section(compiler, 'attr-spread-directive'),
    buildWarns: build.out.includes('The "set:html" directive cannot be applied dynamically'),
  })
  row('compiler.attr-spread-directives', section(compiler, 'attr-spread-directives'))

  const text = read('dist/text/index.html')
  for (const [group, variants] of Object.entries(grouped(Object.fromEntries(ids(text, '').map((id) => [id, section(text, id)]))))) row(group, variants)

  const ws = whitespaceCases('dist')
  row('whitespace.jsx-cases', ws.jsx)
  row('whitespace.verbatim', ws.verbatim)

  const head = read('dist/head/index.html')
  row('head.jsonld', {
    escapedText: elements(head, 'script[data-probe="jsonld-escaped"]').length === 1 ? head.slice(head.indexOf('>', head.indexOf('data-probe="jsonld-escaped"')) + 1, head.indexOf('</script>')) : null,
    // The tokenizer ends a script element at the first `</script`, as a browser does: the raw
    // row's leaked paragraph is a real element.
    leakedElements: elements(head, 'section[data-probe="jsonld-raw"] p').length,
  })

  const home = read('dist/index.html')
  const islands = elements(home, 'astro-island')
  row('islands.wrapper', {
    count: islands.length,
    attributeNames: [...new Set(islands.flatMap((i) => Object.keys(i.attrs)))].sort(),
    client: islands.map((i) => i.attrs.client),
    props: islands.map((i) => i.attrs.props),
  })
  // What the renderer writes beside each island, in page order.
  row('islands.injected-siblings', Object.fromEntries(ids(home, 'island-').filter((id) => id !== 'island-none').map((id) => [id, elements(home, `section[data-probe="${id}"] > *`).map((e) => e.tag)])))
  row('islands.no-directive', {
    wrappers: elements(home, 'section[data-probe="island-none"] astro-island').length,
    children: elements(home, 'section[data-probe="island-none"] > *').map((e) => e.tag),
  })
  row('islands.children-from-astro', {
    hydrated: elements(home, 'section[data-probe="island-children"] [data-plain] > *').map((e) => e.tag),
    static: elements(home, 'section[data-probe="static-children"] [data-plain] > *').map((e) => e.tag),
  })
  // React `useId` values: one prefix per rendered component, hydrated or not.
  const useIds = [...elements(home, '[id^="base-ui-"]').map((e) => e.attrs.id), ...elements(home, '[data-use-id]').map((e) => e.attrs['data-use-id'])]
  row('islands.use-id', {
    distinctIslandPrefixes: new Set(islands.map((i) => i.attrs.prefix)).size,
    distinctIdPrefixes: new Set(useIds.map((id) => id.replace(/^base-ui-/, '').split('R_')[0])).size,
    renderedComponents: elements(home, 'section[data-probe]').length,
  })
  row('islands.portal-server-html', {
    popupInServerHtml: elements(home, 'section[data-probe="island-portal"] .nav-sheet').length,
    triggerInServerHtml: elements(home, 'section[data-probe="island-portal"] .nav-trigger').length,
  })
  const scripts = (page: string) => elements(read('dist', page), 'script').length
  row('islands.script-elements', { '/': scripts('index.html'), '/pay': scripts('pay/index.html'), '/text': scripts('text/index.html'), '/whitespace (static React)': scripts('whitespace/index.html') })

  const sheets = files(join(work, 'dist/_astro')).filter((f) => f.endsWith('.css'))
  const css = sheets.map((f) => read('dist/_astro', f)).join('\n')
  row('tailwind.compiled', {
    stylesheetFiles: sheets.length,
    linkedFromIslandPage: elements(home, 'link[rel="stylesheet"]').length,
    inlineStyleElements: elements(home, 'head style').length,
    astroClass: css.includes('.font-bold{'),
    tsxClass: css.includes('.underline{'),
    authoredRule: css.includes('.pos>:first-child{'),
  })
  row('assets.default', {
    publicFileAt: files(join(work, 'dist')).filter((f) => f.endsWith('probe-asset.txt')),
    generatedBeside: files(join(work, 'dist/_astro')).filter((f) => f.endsWith('.js')).length > 0,
  })
}

function node() {
  const version = run(['node', '--version']).out.trim()
  const bin = 'node_modules/astro/bin/astro.mjs'
  const check = must('check (Node runtime)', ['node', bin, 'check', '--config', 'probe.config.mjs'])
  const build = must('build (Node runtime)', ['node', bin, 'build', '--config', 'probe.config.mjs'], { PROBE_OUT: 'dist-node' })
  const same = (page: string) => existsSync(join(work, 'dist-node', page)) && existsSync(join(work, 'dist', page)) && read('dist-node', page) === read('dist', page)
  // The Node version is whatever this machine has, so the row keeps the runtime's name only.
  const name = (runtime: string | null) => runtime?.split(' ')[0] ?? null
  row('runtime.node', { check: check.code, build: build.code, configLoadedBy: name(configLoadedBy(check.out)), pagesRenderedBy: name(builtBy('dist-node')), sameHtmlAsBun: ['text/index.html', 'compiler/index.html', 'whitespace/index.html', 'head/index.html'].every(same) })
  store.measurements['runtime.node.version'] = version
}

function variants() {
  for (const format of FORMATS) {
    const out = `dist-${format}`
    must(`build format=${format}`, astro('build', '--config', 'probe.config.mjs'), { PROBE_OUT: out, PROBE_FORMAT: format })
    const html = files(join(work, out)).filter((f) => f.endsWith('.html'))
    const pathname = (file: string) => {
      const page = html.includes(file) ? read(out, file) : ''
      const at = page.indexOf('<p data-probe="pathname">')
      return at < 0 ? null : page.slice(at + 25, page.indexOf('</p>', at))
    }
    const of = (route: string) => html.find((f) => f === `${route}.html` || f === `${route}/index.html`) ?? null
    // A server that maps a path to that file, or a directory to its `index.html`, and nothing
    // else (`mochi serve`, src/serve.rs): which request paths it can answer from this layout.
    const plain = (path: string) => html.includes(path.replace(/^\//, '')) || html.includes(`${path.replace(/^\/|\/$/g, '')}/index.html`)
    row(`serving.layout.${format}`, {
      html: html.filter((f) => ['pay', 'a', 'models'].some((r) => f.startsWith(r))),
      pathname: Object.fromEntries(['pay', 'a', 'a/b', 'models'].map((r) => [`/${r}`, of(r) ? pathname(of(r)!) : null])),
      answeredByFileOrDirectoryIndexOnly: Object.fromEntries(['/pay', '/pay/', '/a', '/a/', '/a/b', '/a/b/', '/models', '/models/'].map((p) => [p, plain(p)])),
    })
  }
  for (const { id, env: variant } of SERVED.slice(FORMATS.length)) must(`build ${id}`, astro('build', '--config', 'probe.config.mjs'), { PROBE_OUT: `dist-${id}`, ...variant })
  // The whitespace rows rest on `compressHTML`, which is on by default: the same page with it off.
  must('build compressHTML=false', astro('build', '--config', 'probe.config.mjs'), { PROBE_OUT: 'dist-uncompressed', PROBE_COMPRESS: 'false' })
  row('whitespace.uncompressed', Object.fromEntries(Object.entries(whitespaceCases('dist-uncompressed').jsx).map(([name, value]) => [name, value.astro])))
  must('build assets=_mochi', astro('build', '--config', 'probe.config.mjs'), { PROBE_OUT: 'dist-assets', PROBE_ASSETS: '_mochi' })
  const all = files(join(work, 'dist-assets'))
  row('assets.renamed', {
    publicFileAt: all.filter((f) => f.endsWith('probe-asset.txt')),
    generatedUnder: [...new Set(all.filter((f) => f.endsWith('.js') || f.endsWith('.css')).map((f) => f.split('/')[0]))],
    filesUnderAstroDir: all.filter((f) => f.startsWith('_astro/')).length,
  })
}

function checkRows() {
  const target = join(work, 'src/pages/check-rows')
  cpSync(join(here, 'check-rows'), target, { recursive: true })
  const check = run(astro('check'))
  const build = run(astro('build', '--config', 'probe.config.mjs'), { PROBE_OUT: 'dist-check-rows' })
  rmSync(target, { recursive: true, force: true })
  console.log(`ok   type-check rows: check exit=${check.code} (non-zero is expected), build exit=${build.code}`)
  for (const name of readdirSync(join(here, 'check-rows')).sort()) {
    const lines = check.out.split('\n').filter((l) => l.startsWith(`src/pages/check-rows/${name}:`) && l.includes(' - error '))
    row(`types.${name.replace('.astro', '')}`, {
      errors: lines.length,
      codes: [...new Set(lines.map((l) => l.match(/ts\((\d+)\)/)?.[1] ?? '?'))],
      rejected: [...new Set(lines.flatMap((l) => [...(l.match(/Type '\{([^}]*)\}'/)?.[1] ?? '').matchAll(/(\w+):/g)].map((m) => m[1])))].filter((n) => n !== 'children' && n !== 'd').sort(),
    })
  }
  if (build.code !== 0) {
    failures.push('build with the type-check rows failed (the compiler does not type-check)')
    return
  }
  const alpine = read('dist-check-rows/check-rows/alpine/index.html')
  for (const id of ids(alpine, 'attr-')) row(`compiler.${id}`, section(alpine, id))
  // A brace written as template text. Each is built alone: a page the compiler refuses fails the
  // whole build, so it cannot sit in the clean project.
  const alone = (name: string, text: string) => {
    const page = join(work, `src/pages/${name}.astro`)
    rmSync(join(work, 'dist-alone'), { recursive: true, force: true })
    writeFileSync(page, `---\n---\n<p>${text}</p>\n`)
    const built = run(astro('build', '--config', 'probe.config.mjs'), { PROBE_OUT: 'dist-alone' })
    rmSync(page)
    const out = join(work, 'dist-alone', name, 'index.html')
    return { buildExit: built.code, error: built.out.match(/\[CompilerError\] (.*)/)?.[1] ?? null, html: existsSync(out) ? readFileSync(out, 'utf8') : null }
  }
  row('text.brace-raw', { open: alone('brace-open', 'a { b'), close: alone('brace-close', 'a } b') })
}

/** A page of about 5,000 elements shaped like a captured body: nested, classed, with text. */
function scalePage(cards: number) {
  const card = (i: number) => `      <article class="card card--${i % 7} flex flex-col gap-4 rounded-lg p-6" data-index="${i}">
        <header class="card__head flex items-center justify-between">
          <h3 class="card__title text-lg font-semibold">Card ${i}</h3>
          <span class="card__tag text-xs uppercase">Tag ${i % 13}</span>
        </header>
        <p class="card__body text-sm">
          Row ${i} holds{' '}
          <a class="card__link underline" href="/item/${i}">a link</a>
          {' '}and <strong>bold</strong> text.
        </p>
        <ul class="card__list grid grid-cols-2 gap-2">
          <li class="card__item"><svg viewBox="0 0 16 16" width="16" height="16"><path d="M0 0h16v16H0z" stroke-width="2"></path></svg></li>
          <li class="card__item"><img src="/_astro/probe-asset.txt" alt="" width="16" height="16" /></li>
        </ul>
      </article>`
  return `---
---
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>Scale row</title>
  </head>
  <body>
    <main class="grid">
${Array.from({ length: cards }, (_, i) => card(i)).join('\n')}
    </main>
  </body>
</html>
`
}

function scale() {
  const page = join(work, 'src/pages/scale.astro')
  // Three samples of each command: one sample on a shared machine says little.
  const SAMPLES = 3
  const sample = (cmd: string[], extra: Record<string, string> = {}) => Array.from({ length: SAMPLES }, () => run(cmd, extra))
  const both = () => ({ check: sample(astro('check')), build: sample(astro('build', '--config', 'probe.config.mjs'), { PROBE_OUT: 'dist-scale' }) })
  const baseline = both()
  writeFileSync(page, scalePage(385))
  const withPage = both()
  const bin = 'node_modules/astro/bin/astro.mjs'
  const underNode = { check: sample(['node', bin, 'check']), build: sample(['node', bin, 'build', '--config', 'probe.config.mjs'], { PROBE_OUT: 'dist-scale-node' }) }
  const built = existsSync(join(work, 'dist-scale/scale/index.html')) ? read('dist-scale/scale/index.html') : ''
  const count = elements(built, '*').length
  rmSync(page)
  const pick = (runs: ReturnType<typeof run>[]) => ({
    exits: runs.map((m) => m.code),
    wallMs: runs.map((m) => m.ms).sort((a, b) => a - b),
    peakRssMb: runs.map((m) => m.peakRssMb ?? -1).sort((a, b) => a - b),
  })
  store.measurements['scale'] = {
    elements: count,
    sourceBytes: scalePage(385).length,
    builtBytes: built.length,
    baseline: { check: pick(baseline.check), build: pick(baseline.build) },
    withPage: { check: pick(withPage.check), build: pick(withPage.build) },
    withPageUnderNode: { check: pick(underNode.check), build: pick(underNode.build) },
    renderedBy: store.rows['runtime.bun'] ? (store.rows['runtime.bun'] as { pagesRenderedBy: string }).pagesRenderedBy : null,
  }
  // Times and memory are measurements (machine-dependent, not compared); the row asserts only
  // that the page has the intended size and that both commands accept it.
  const worst = (runs: ReturnType<typeof run>[]) => Math.max(...runs.map((m) => m.code ?? 1))
  row('scale.page', { elements: count, checkExit: worst(withPage.check), buildExit: worst(withPage.build) })
  console.log('ok   scale', JSON.stringify(store.measurements['scale']))
}

async function preview() {
  // `astro preview` keeps one server per project root, recorded in a lock file. Started without a
  // terminal it detaches into the background, so ending the process that launched it leaves it
  // serving; `astro preview stop` is what ends it. Each build is therefore started, queried and
  // stopped in turn, and a server that cannot be stopped ends the phase rather than being left
  // behind under the next one.
  const paths = ['/pay', '/pay/', '/a', '/a/', '/a/b', '/a/b/', '/models', '/models/', '/missing']
  const status = () => run(astro('preview', 'status')).out
  const stop = () => {
    if (status().includes('No preview server is running')) return true
    run(astro('preview', 'stop'))
    return status().includes('No preview server is running')
  }
  if (!stop()) {
    failures.push(`a preview server of this project is already running and could not be stopped; run \`bun --bun astro preview stop\` in ${work}`)
    return
  }
  let port = Number(process.env.PROBE_PORT ?? 4871)
  const lifecycle: Record<string, Json> = {}
  for (const { id, env: variant } of SERVED) {
    port += 1
    const extra = { PROBE_OUT: `dist-${id}`, ...variant }
    const launcher = Bun.spawn(astro('preview', '--config', 'probe.config.mjs', '--port', String(port), '--host', '127.0.0.1'), { cwd: work, env: { ...env, ...extra }, stdout: 'pipe', stderr: 'pipe' })
    try {
      let up = false
      for (let i = 0; i < 100 && !up; i++) {
        await Bun.sleep(100)
        up = await fetch(`http://127.0.0.1:${port}/`, { redirect: 'manual' }).then(() => true, () => false)
      }
      if (!up) {
        failures.push(`astro preview (${id}) did not answer on 127.0.0.1:${port}: ${status().trim()}`)
        continue
      }
      const answers: Record<string, Json> = {}
      for (const path of paths) {
        const res = await fetch(`http://127.0.0.1:${port}${path}`, { redirect: 'manual' })
        const body = await res.text()
        const at = body.indexOf('<p data-probe="route">')
        answers[path] = { status: res.status, location: res.headers.get('location'), route: at < 0 ? null : body.slice(at + 22, body.indexOf('</p>', at)) }
      }
      row(`serving.preview.${id}`, answers)
      if (id === SERVED[0].id) {
        // Measured once: what the server is, whether a second start is refused, and whether
        // ending the launcher ends the server.
        lifecycle.reportedAs = status().includes('background') ? 'background' : 'foreground'
        lifecycle.secondStartRefused = run(astro('preview', '--config', 'probe.config.mjs', '--port', String(port + 50), '--host', '127.0.0.1'), extra).out.includes('already running')
        launcher.kill()
        await launcher.exited
        lifecycle.servesAfterLauncherKilled = await fetch(`http://127.0.0.1:${port}/`, { redirect: 'manual' }).then(() => true, () => false)
      }
    } finally {
      launcher.kill()
      await launcher.exited
      const stopped = stop()
      if (id === SERVED[0].id) lifecycle.stoppedByStopCommand = stopped
      if (!stopped) failures.push(`the preview server on 127.0.0.1:${port} could not be stopped: ${status().trim()}; run \`bun --bun astro preview stop\` in ${work}`)
    }
    if (failures.some((f) => f.includes('could not be stopped'))) break
  }
  if (Object.keys(lifecycle).length) row('serving.preview.lifecycle', lifecycle)
}

async function browser() {
  // The parity driver already finds Playwright and a Chromium binary and holds the launch flags.
  const { launch, loadPlaywright } = await import(join(repo, 'benchmarks/src/parity/driver.ts'))
  const chromium = await launch(loadPlaywright())
  const origin = 'http://astro-probe.invalid'
  const types: Record<string, string> = { html: 'text/html; charset=utf-8', js: 'text/javascript', css: 'text/css', txt: 'text/plain' }
  try {
    const context = await chromium.newContext()
    // Built files are answered from disk: no port is opened and nothing leaves the machine.
    await context.route('**/*', (route: any) => {
      const url = new URL(route.request().url())
      const path = url.pathname.endsWith('/') ? `${url.pathname}index.html` : url.pathname
      const file = join(work, 'dist', path)
      if (url.origin !== origin || !existsSync(file) || statSync(file).isDirectory()) return route.fulfill({ status: 404, body: 'not found' })
      return route.fulfill({ status: 200, contentType: types[file.split('.').pop()!] ?? 'application/octet-stream', body: readFileSync(file) })
    })
    const page = await context.newPage()
    const consoleErrors: string[] = []
    page.on('console', (m: any) => m.type() === 'error' && consoleErrors.push(m.text()))
    page.on('pageerror', (e: Error) => consoleErrors.push(String(e)))

    // What a browser makes of each text and attribute row.
    await page.goto(`${origin}/text/`)
    const decoded = await page.evaluate(() =>
      Object.fromEntries(
        [...document.querySelectorAll('section[data-probe]')].map((s) => {
          const a = s.querySelector('a')
          const value = a ? { title: a.getAttribute('title'), href: a.getAttribute('href') } : (s.querySelector('textarea') as HTMLTextAreaElement | null)?.value ?? s.textContent
          return [s.getAttribute('data-probe'), value]
        }),
      ),
    )
    const dom: Record<string, Record<string, Json>> = { text: {}, attr: {} }
    for (const [group, variants] of Object.entries(grouped(decoded as Record<string, Json>))) {
      const [kind, name] = group.split('.')
      dom[kind][name] = variants
    }
    row('dom.text', dom.text)
    row('dom.attr', dom.attr)

    await page.goto(`${origin}/head/`)
    row('dom.jsonld', await page.evaluate(() => {
      const want = document.querySelector('#expected')!.getAttribute('data-json')
      const parses = (el: Element | null) => {
        try {
          return JSON.stringify(JSON.parse(el?.textContent ?? '')) === want
        } catch {
          return false
        }
      }
      return {
        escapedParsesToTheValue: parses(document.querySelector('script[data-probe="jsonld-escaped"]')),
        rawParsesToTheValue: parses(document.querySelector('section[data-probe="jsonld-raw"] script')),
        leakedElements: document.querySelectorAll('section[data-probe="jsonld-raw"] p').length,
      }
    }))

    // Whitespace: the Astro template markup, the same TSX rendered by Astro's React renderer, and
    // React's own renderToStaticMarkup, compared as DOM (comment nodes removed, text normalized).
    const require = createRequire(join(work, 'noop.js'))
    const { renderToStaticMarkup } = require('react-dom/server')
    const { createElement } = require('react')
    const { Whitespace } = await import(join(work, 'src/components/probe/whitespace.tsx'))
    const reference: string = renderToStaticMarkup(createElement(Whitespace))
    await page.goto(`${origin}/whitespace/`)
    const ws = await page.evaluate((markup: string) => {
      const strip = (root: Element) => {
        const clone = root.cloneNode(true) as Element
        const walker = document.createTreeWalker(clone, NodeFilter.SHOW_COMMENT)
        const comments: Node[] = []
        while (walker.nextNode()) comments.push(walker.currentNode)
        for (const c of comments) c.parentNode!.removeChild(c)
        clone.normalize()
        return clone
      }
      const ref = new DOMParser().parseFromString(markup, 'text/html').querySelector('[data-ws]')!
      const out: Record<string, { astroEqualsReact: boolean; reactInAstroEqualsReact: boolean; astroText: string; reactText: string }> = {}
      for (const want of ref.querySelectorAll('[data-case]')) {
        const name = want.getAttribute('data-case')!
        const astro = document.querySelector(`[data-ws="astro"] [data-case="${name}"]`)!
        const inAstro = document.querySelector(`[data-ws="react"] [data-case="${name}"]`)!
        out[name] = {
          astroEqualsReact: strip(astro).isEqualNode(strip(want)),
          reactInAstroEqualsReact: strip(inAstro).isEqualNode(strip(want)),
          astroText: astro.textContent!,
          reactText: want.textContent!,
        }
      }
      return out
    }, reference)
    const { pre, ...jsxCases } = ws
    row('dom.whitespace.jsx-cases', jsxCases)
    row('dom.whitespace.verbatim', { pre })

    // Islands: hydration, behaviour, ids, the portal, and a child-position selector.
    consoleErrors.length = 0
    const started = Date.now()
    await page.goto(`${origin}/`)
    const hydratedAt = async (probe: string) => {
      await page.waitForFunction((p: string) => !document.querySelector(`section[data-probe="${p}"] astro-island`)!.hasAttribute('ssr'), probe, { timeout: 15000 })
      return Date.now() - started
    }
    const loadMs = await hydratedAt('island-load')
    const idleMs = await hydratedAt('island-idle')
    for (const p of ['island-tabs', 'island-portal', 'island-children']) await hydratedAt(p)
    store.measurements['hydration'] = { 'client:load ms after navigation start': loadMs, 'client:idle ms after navigation start': idleMs }
    const toggle = async (probe: string) => {
      const trigger = page.locator(`section[data-probe="${probe}"] button`)
      const before = await trigger.getAttribute('aria-expanded')
      await trigger.click()
      const after = await trigger.getAttribute('aria-expanded')
      const controls = await trigger.getAttribute('aria-controls')
      const panelVisible = await page.evaluate((p: string) => !(document.querySelector(`section[data-probe="${p}"] .plans > div`) as HTMLElement).hidden, probe)
      return { before, after, panelVisible, controlsResolves: controls ? (await page.locator(`[id="${controls}"]`).count()) === 1 : false }
    }
    row('dom.islands.collapsible', { 'client:load': await toggle('island-load'), 'client:idle': await toggle('island-idle'), 'no directive': await toggle('island-none') })
    // The generated tabs are links (`render={<a href>}`): the click must select the tab without
    // leaving the page under test, so the document cancels the navigation after React has run.
    await page.evaluate(() => document.addEventListener('click', (e) => (e.target as Element).closest('a[href]') && e.preventDefault()))
    await page.locator('section[data-probe="island-tabs"] [role="tab"]').nth(1).click()
    row('dom.islands.tabs', await page.evaluate(() => [...document.querySelectorAll('section[data-probe="island-tabs"] [role="tab"]')].map((t) => t.getAttribute('aria-selected'))))
    const popupBefore = await page.evaluate(() => {
      const popup = document.querySelector('.nav-sheet')
      return { mounted: Boolean(popup), insideIsland: Boolean(popup?.closest('astro-island')), parentIsBody: popup?.parentElement?.parentElement === document.body || popup?.parentElement === document.body, inert: popup?.hasAttribute('inert') ?? null }
    })
    // The fixture's trigger has no content and no size here, so the click is dispatched to it.
    await page.locator('section[data-probe="island-portal"] button').dispatchEvent('click')
    row('dom.islands.portal', {
      afterHydration: popupBefore,
      afterClick: await page.evaluate(() => ({ expanded: document.querySelector('section[data-probe="island-portal"] button')!.getAttribute('aria-expanded'), inert: document.querySelector('.nav-sheet')!.hasAttribute('inert') })),
    })
    row('dom.islands.child-position', await page.evaluate(() => {
      const first = (probe: string) => {
        const s = document.querySelector(`section[data-probe="${probe}"]`)!
        return { firstChild: s.firstElementChild!.tagName.toLowerCase(), componentRootOutline: getComputedStyle(s.querySelector('.plans')!).outlineStyle }
      }
      return { firstIslandOnPage: first('island-load'), laterIsland: first('island-idle'), noDirective: first('island-none') }
    }))
    row('dom.islands.wrapper-display', await page.evaluate(() => [...new Set(['astro-island', 'astro-slot'].map((t) => `${t}:${getComputedStyle(document.querySelector(t)!).display}`))]))
    row('dom.islands.console-errors', consoleErrors.slice())
    store.measurements['browser'] = chromium.version()
  } finally {
    await chromium.close()
  }
}

const steps: Record<Phase, () => void | Promise<void>> = { setup, clean, node, variants, 'check-rows': checkRows, scale, preview, browser }
for (const phase of PHASES) {
  if (!only.includes(phase)) continue
  console.log(`--- ${phase}`)
  try {
    await steps[phase]()
    if (!store.ran.includes(phase)) store.ran.push(phase)
  } catch (error) {
    failures.push(`${phase}: ${(error as Error).message.split('\n')[0]}`)
    console.log(`FAIL ${phase}: ${(error as Error).message.split('\n').slice(0, 6).join('\n')}`)
  }
  mkdirSync(work, { recursive: true })
  writeFileSync(observedPath, JSON.stringify(store, null, 2) + '\n')
}

type Expected = { rows: { id: string; phase: Phase; assumed: string; expected: Json; decision: string }[] }
const expectedPath = join(here, 'expected.json')
const table: Expected = JSON.parse(readFileSync(expectedPath, 'utf8'))
const same = (a: Json, b: Json) => JSON.stringify(a) === JSON.stringify(b)
let notRun = 0
for (const r of table.rows) {
  if (!r.assumed?.trim() || !r.decision?.trim()) failures.push(`${r.id}: no ${r.assumed?.trim() ? 'decision' : 'assumption'} recorded`)
  if (!(r.id in store.rows)) {
    notRun += 1
    console.log(`not-run ${r.id} (phase ${r.phase})`)
  } else if (update) {
    r.expected = store.rows[r.id]
  } else if (!same(r.expected, store.rows[r.id])) {
    failures.push(`${r.id}: observed differs from expected`)
    console.log(`DIFF ${r.id}\n  expected ${JSON.stringify(r.expected)}\n  observed ${JSON.stringify(store.rows[r.id])}`)
  }
}
const known = new Set(table.rows.map((r) => r.id))
for (const id of Object.keys(store.rows)) if (!known.has(id)) failures.push(`${id}: observed but has no row in expected.json`)
if (update) writeFileSync(expectedPath, JSON.stringify(table, null, 2) + '\n')

console.log(`\n${table.rows.length} rows, ${table.rows.length - notRun} observed, ${notRun} not run, ${failures.length} failure(s)`)
for (const f of failures) console.log(`  FAIL ${f}`)
process.exit(failures.length ? 1 : notRun ? 2 : 0)
