# Astro scaffold probe: the pinned tuple and the syntax rules

Date: 2026-11-25. Increment S2 (task astro-00). Inputs for the Astro writer (astro-03 to
astro-10), for the trailing-slash and serving decision (D10) and for the hydration
directive, which the plan lists as conditional until this probe.

Every row below was observed by `tests/fixtures/astro-probe/probe.ts`. The figures in this
note come from one complete run on 2026-11-26, started from an empty work directory; an
earlier complete run on 2026-11-25 recorded the same 81 values. The machine was shared with
seven other builds during both, so every time below is noisy.

## Result

- Frozen install, `astro check` and `astro build` exit 0 under Bun 1.4.4, and the rows
  prove the runtime: the Astro config was loaded by `bun 1.4.4` and the pages were rendered
  by `bun 1.4.4`. The brief's fallback (Node for Astro) is not needed. Node v24.20.0 also
  checks and builds the project, with byte-equal HTML on the four compared pages.
- 81 rows, 81 observed, 0 differ from `expected.json`, every row has an assumption and a
  decision.
- A generated composition, its data module and its `components/ui` wrapper pass
  `astro check` under TypeScript 6.0.3 unchanged (three compositions and three wrappers
  were checked; the result is 0 errors, 0 warnings, 1 hint).
- One page of 5,011 elements checks and builds in single-digit seconds with a peak
  resident set under 1 GB (table under Measurements).

## What exists

| Path | Purpose |
| --- | --- |
| `src/astro_template/{package.json,bun.lock,astro.config.mjs,tsconfig.json,.bun-version}` | The template source. Nothing else is in the directory and nothing in the crate reads it yet; that is astro-04. |
| `tests/fixtures/astro-probe/probe.ts` | The opt-in probe. Not run by `cargo test` or `bun test`. |
| `tests/fixtures/astro-probe/expected.json` | One entry per row: `assumed`, `expected` (the observed value the next run is compared with) and `decision`. |
| `tests/fixtures/astro-probe/project/` | The probe pages, three generated compositions with their wrappers and data module, and two hand-written probe components. |
| `tests/fixtures/astro-probe/check-rows/` | Pages that are expected to fail the type check; copied in for one phase only. |
| `tests/fixtures/astro-probe/probe.config.mjs`, `tsconfig.strict.json` | The template config with `build.format`, `build.assets`, `compressHTML`, `trailingSlash` and `outDir` read from the environment, and the tsconfig that extends Astro's preset. The template files are never edited by the probe. |

Why a separate directory (condition 2 of the standing rule): `src/export_template/package.json`
pins TanStack packages, vite 8.3.6 and TypeScript 7.0.2. Astro 7.4.13 needs vite `^8.3.8`
and `@astrojs/check` 0.9.12 accepts TypeScript `^5.0.0 || ^6.0.0`, so one manifest and one
lockfile cannot hold both targets. The four template files share no line with the TanStack
ones except the tsconfig compiler options, which were copied and reduced.

The generated files under `project/src/components/{tabs,dialog,collapsible,ui}` and
`project/src/data/tabs` are the output of `semantic::emit::emit` at 3fa794e for
`tests/fixtures/semantic/tabs-aria.html`, `tests/fixtures/semantic/dialog.html` with
`dialog-react.js`, and the collapsible HTML of the test
`a_collapsible_keeps_everything_else_inside_its_root` (tests/semantic.rs:959). They were
regenerated on 2026-11-26 with a throwaway example and compared with `cmp`: all seven
files are byte-equal. The example is not committed.

## How to run

```sh
bun tests/fixtures/astro-probe/probe.ts                                  # setup, clean, node, variants, check-rows, scale
PROBE_PORT=47310 bun tests/fixtures/astro-probe/probe.ts --only preview  # needs loopback ports
bun tests/fixtures/astro-probe/probe.ts --only browser                   # needs a Chromium binary
```

Observed on 2026-11-26: the first command ended with `81 rows, 64 observed, 17 not run,
0 failure(s)` (exit 2, which means only that phases remain), the second with 70 observed,
the third with `81 rows, 81 observed, 0 not run, 0 failure(s)` (exit 0). The work
directory is `.mochi/astro-probe` (git-ignored); observations accumulate in its
`observed.json`. `--update` writes the observed values into `expected.json`.

The probe has to run outside the command sandbox, for two measured reasons:

- `bun install --frozen-lockfile` fails inside it with
  `cannot write files to cache directory "~/.bun/install/cache/": EPERM`.
- `bun --bun astro ...` works by putting a `node` that is Bun first on `PATH`. Inside the
  sandbox that shim is not created and the script runs under the real Node with no message:
  the same `bun --bun astro check --config probe.config.mjs` printed
  `probe-runtime: node v24.20.0` inside the sandbox and `bun 1.4.4` outside it. Row
  `runtime.bun` exists so that a run in the wrong runtime fails instead of passing quietly.

The browser phase opens no port: Playwright answers each request from `dist` on disk. It
reuses `launch` and `loadPlaywright` from `benchmarks/src/parity/driver.ts`.

## Environment

| Item | Value |
| --- | --- |
| OS | Darwin 27.0.0 arm64 |
| Bun | 1.4.4+38afee6c8 |
| Node, for the `node` phase and one scale column | v24.20.0 |
| Browser | Chromium headless shell 158.0.8127.18 |

## Pins

Registry latest fetched on 2026-11-26 from `https://registry.npmjs.org/<name>/latest`.

| Package | Pinned | Registry latest | Note |
| --- | --- | --- | --- |
| `astro` | 7.4.13 | 7.4.13 | declares node `>=22.23.4`, depends on vite `^8.3.8` (read from the installed package) |
| `@astrojs/react` | 7.1.9 | 7.1.9 | |
| `@astrojs/check` | 0.9.12 | 0.9.12 | peers typescript `^5.0.0 \|\| ^6.0.0` (read from the installed package) |
| `typescript` | 6.0.3 | 7.0.2 | 7.x is outside the peer range of `@astrojs/check` |
| `react`, `react-dom` | 19.3.1 | 19.3.1 | same pins as `src/export_template` |
| `@types/react` | 19.3.0 | 19.3.3 | same pin as `src/export_template` |
| `@types/react-dom` | 19.3.0 | 19.3.0 | |
| `@base-ui/react` | 1.9.0 | 1.9.0 | same pin as `src/export_template` |
| `tailwindcss`, `@tailwindcss/vite` | 4.3.5 | 4.3.5 | same pins as `src/export_template` |
| `vite` | not in the manifest | 8.4.0 | the lockfile resolves 8.3.8; only the lockfile holds it |

No motion, style-to-object, nitro or TanStack package is in the manifest. Every script sets
`ASTRO_TELEMETRY_DISABLED=1`.

## What the probe changes in the plan

Rows whose assumption was false or unknown, and what the writer does instead:

1. **A `set:` name cannot be carried at all** (`compiler.attr-spread-directive`,
   `compiler.attr-spread-directives`). astro-03 assumed a spread makes every directive
   name inert. Through a spread `set:html` and `set:text` are dropped (the build warns for
   `set:html`) and `class:list` is rewritten to `class`. The other prefixes (`client:`,
   `is:`, `define:`, `transition:`, `server:`) do reach the output through a spread. The
   writer drops a captured `set:*` or `class:list` attribute itself and reports a gap.
2. **`slot` on a direct child of a component goes through a spread**
   (`compiler.slot-attr-layout`, `compiler.slot-attr-layout-spread`). Written plainly, the
   child is removed from the output when the component has no slot of that name.
3. **Every `&` in template text is written as `&amp;`, and an attribute value holding `&`
   is written as an expression** (`text.copy`, `attr.copy`, `dom.text`, `dom.attr`). The
   compiler passes a raw `&copy 2024` through and the browser decodes it to `© 2024`. The
   TSX rule, which escapes `&` only before a terminated reference, is not enough.
4. **A raw `{` or `}` in template text fails the whole build** (`text.brace-raw`), not one
   page. Both are always escaped.
5. **Verbatim text is written directly between the tags, and a leading line break is
   doubled** (`whitespace.verbatim`, `text.prelead`, `text.arealead`). The TSX layout puts
   the expression on its own indented line, which in `.astro` puts that indentation inside
   the `pre`. Astro also does not compensate for the line break an HTML parser drops after
   `<pre>` and `<textarea>`; React's server renderer does.
6. **`compressHTML` must stay on** (`whitespace.uncompressed`). The six collapsed-text
   cases are DOM-equal to React's `renderToStaticMarkup` only with the default; with it off
   adjacent inline elements gain a space.
7. **The trailing slash is a project-wide setting, not a per-route one**
   (`serving.preview.*`). Under the default `trailingSlash`, `astro preview` answers `/pay`
   and `/pay/` with 200 in every `build.format`; `preserve` buys nothing. `always` and
   `never` answer the other form with 404, not a redirect. `build.format: directory` is the
   only layout a file-or-directory-index server (`mochi serve`) can serve in full
   (`serving.layout.*`).
8. **`astro preview` is not a foreground server** (`serving.preview.lifecycle`). Started
   without a terminal it detaches, allows one server per project, survives the process
   that started it and is ended only by `astro preview stop`. The verification harness
   serves `dist` itself.
9. **`client:load` on every interactive composition** (`dom.islands.collapsible`). Both
   directives hydrate the Base UI Collapsible; `client:idle` adds a script and waits for an
   idle callback. Measured once, with files answered from disk: `client:load` hydrated 315
   ms and `client:idle` 324 ms after navigation start, so the probe shows no cost that
   would justify the later directive.
10. **An island changes what a child-position selector matches**
    (`islands.injected-siblings`, `dom.islands.child-position`). The first island of a page
    is preceded in the body by one `style` and two `script` elements, the first use of
    another directive by one more `script`, and the component root sits inside
    `astro-island`. `> :first-child` across the wrapper never reaches the component root.
    That is a reported gap, counted by astro-10.
11. **No children are passed from `.astro` into an island**
    (`islands.children-from-astro`): they would sit inside an `astro-slot` element.

Rows that confirmed the assumption and need no branch: self-closing non-void elements,
`{' '}` boundary spaces, braces and angle brackets as expressions, `xlink:href`, `@click`,
`:class`, `x-on:click`, custom elements, hyphenated names, the Base UI dialog portal, the
uncontrolled tabs, `useId` values (distinct per component), JSON-LD through `set:html` with
`<` as `<`, one linked Tailwind stylesheet, and `build.assets` renamed when a capture
serves `/_astro/`.

The tsconfig keeps explicit options and does not extend `astro/tsconfigs/strict`. The
preset (read from the installed package) adds `verbatimModuleSyntax`, `isolatedModules`,
`allowJs`, `target: ESNext`, `jsx: preserve` and `include: **/*`. It rejects nothing in the
generated files (`types.tsconfig-strict`), so either choice type-checks today; the explicit
file was kept because it is the TanStack tsconfig minus the Vite and Node types plus
`jsxImportSource`, which keeps the two targets' compiler options otherwise the same.
Extending the preset later is a one-line change that this row already covers.

## Rows

"Assumed before the run" is what the brief, a task or the first reading of the docs
expected; "unknown" and "assumed, not run" are marked as such. The exact observed values
are the `expected` fields of `tests/fixtures/astro-probe/expected.json`.

### Runtime

| Row | Assumed before the run | Observed | Decision |
| --- | --- | --- | --- |
| `runtime.frozen-install` | `bun install --frozen-lockfile` succeeds from the committed lockfile and leaves it unchanged. | Exit 0. The lockfile in the work directory is byte-equal to the committed one after the install. | Template source: package.json and bun.lock are shipped as committed; the template test of astro-12 can compare lockfile bytes. |
| `runtime.installed` | astro 7.4.13 declares Node >=22.23.4 and vite ^8.3.8, @astrojs/check peers TypeScript ^5 or ^6, and every pin installs at exactly its version. | Every pin is installed at exactly its version. Installed `astro` declares node `>=22.23.4` and vite `^8.3.8`; installed `@astrojs/check` peers typescript `^5.0.0 \|\| ^6.0.0`. The lockfile resolves vite 8.3.8. | Separate manifest (condition 2): the tuple resolves vite 8.3.8 and TypeScript 6.0.3, which the shared manifest (vite 8.3.6, TypeScript 7.0.2) cannot hold. astro-06 records the Vite difference between targets. |
| `runtime.bun` | Assumed, not run: `bun --bun astro check` and `bun --bun astro build` work under Bun 1.4.4 although Astro declares only a Node engine. | `bun run check` exit 0, `bun run build` exit 0. The config was loaded by `bun 1.4.4` and the pages were rendered by `bun 1.4.4`. | Runtime: the template scripts are `bun --bun astro ...`; Node is not added to the verify list (astro-04) or to the CI job (astro-12). The row also proves the runtime, because inside a filesystem sandbox `bun --bun` silently runs the `node` on PATH. |
| `runtime.node` | The same project checks and builds under Node >=22.23.4 with the same HTML. | Check exit 0 and build exit 0 under Node v24.20.0; config loaded and pages rendered by node. The four compared pages (`text`, `compiler`, `whitespace`, `head`) are byte-equal to the Bun build. | Runtime fallback: Node is a working second runtime, so the brief's fallback (Node for Astro) stays available without a template change; it is not required. |

### Serving

| Row | Assumed before the run | Observed | Decision |
| --- | --- | --- | --- |
| `serving.layout.directory` | `build.format: directory` writes `<route>/index.html` for every route. | `pay/index.html`, `a/index.html`, `a/b/index.html`, `models/index.html`. `Astro.url.pathname`: `/pay/`, `/a/`, `/a/b/`, `/models/`. A file-or-directory-index server answers all eight request paths. | D10 for Astro: `directory` (the default) is the format. It is the only one a file server that maps a directory to its index (`mochi serve`, src/serve.rs) can serve in full, and `Astro.url.pathname` then always ends in a slash, so the pathname prop is the literal captured path (astro-09). |
| `serving.layout.file` | `build.format: file` writes `<route>.html`. | `pay.html`, `a.html`, `a/b.html`, `models.html`. `Astro.url.pathname`: `/pay.html`, `/a.html`, `/a/b.html`, `/models.html`. A file-or-directory-index server answers none of the eight request paths. | Not used: `Astro.url.pathname` becomes `/pay.html` and a plain file server answers neither `/pay` nor `/pay/`. |
| `serving.layout.preserve` | `build.format: preserve` follows the page file shape, so a captured trailing slash can be encoded as `index.astro`. | `pay.html`, `a.html`, `a/b.html`, `models/index.html`. `Astro.url.pathname`: `/pay.html`, `/a.html`, `/a/b.html`, `/models/`. A file-or-directory-index server answers only `/models` and `/models/`. | Not used: the slash is encoded in the layout only, a plain file server answers only the index pages, and `astro preview` does not tell the two forms apart (serving.preview.preserve). |
| `serving.preview.directory` | Assumed: `astro preview` answers the form that matches the layout and redirects or refuses the other. | All eight paths answer 200 with the right page and no `Location`; `/missing` answers 404. | D10: with the default `trailingSlash`, a captured trailing-slash distinction is not reproduced; both forms answer 200 and the writer records a gap for a capture that redirects one to the other. |
| `serving.preview.file` | Assumed: under `file`, `/pay/` is not answered. | Identical to `directory`: all eight paths 200, `/pay/` included. | Same decision as serving.preview.directory: the format does not change which forms are answered. |
| `serving.preview.preserve` | Assumed: under `preserve`, each route answers only in its captured form. | Identical to `directory`: all eight paths 200. | Same decision as serving.preview.directory: `preserve` buys no per-route distinction. |
| `serving.preview.slash-always` | Unknown: what `trailingSlash: always` changes in preview. | The four slash forms answer 200; the four slashless forms answer 404, with no redirect. | D10: a project-wide slash policy is available (`trailingSlash`), a per-route one is not; it is set only when every captured route agrees. |
| `serving.preview.slash-never` | Unknown: what `trailingSlash: never` changes in preview. | The four slashless forms answer 200; the four slash forms answer 404, with no redirect. | Same decision as serving.preview.slash-always. |
| `serving.preview.lifecycle` | `astro preview` is a foreground server that ends with the process that started it. | `astro preview status` reports a background server; a second start is refused; the server still answers after the process that launched it is killed; `astro preview stop` ends it. | Serve command for browser runs (astro-08 item 6): the harness serves `dist` itself (`mochi serve`). Started without a terminal, `astro preview` detaches, allows one server per project and is ended only by `astro preview stop`. |

### Compiler

| Row | Assumed before the run | Observed | Decision |
| --- | --- | --- | --- |
| `compiler.self-closing` | Unknown: whether the compiler expands a self-closed non-void element (`<div />`, `<span />`, `<core-tabs />`, `<textarea />`, `<path />`) or leaves a start tag that swallows what follows. | All five are expanded to a start and an end tag and the following `<i>` stays a sibling, for example `<div class="x"></div><i>after</i>` and `<path d="M0 0h1"></path><circle r="1"></circle>`. | Non-void empty elements keep the self-closing form of the TSX arm; the self-closing rule (jsx.rs:1381-1389) does not branch. |
| `compiler.slot-inline` | A literal `<slot>` reaches the output only with `is:inline`. | `<core-tabs><slot name="tab">fallback</slot></core-tabs>` | A captured `<slot>` element is written with `is:inline` (astro-03). |
| `compiler.slot-plain` | Without `is:inline` the compiler takes `<slot>` as its own slot and renders only the fallback. | `<core-tabs>fallback</core-tabs>`: the element is gone. | Same decision as compiler.slot-inline: omitting `is:inline` loses the element. |
| `compiler.slot-attr-plain` | A `slot` attribute on a child of a plain element is an ordinary attribute. | `<div><p slot="x">plain parent</p></div>` | `slot` needs handling only on a direct child of a component. |
| `compiler.slot-attr-layout` | A `slot` attribute on a direct child of a component assigns the child to a named slot; on a nested element it is an ordinary attribute. | `<div class="shell"><div><p slot="x">nested</p></div><p>default</p></div>`: the direct child with `slot="x"` is not in the output, the nested one is. | A direct child of a component must not carry a plain `slot` attribute: the child is dropped when the component has no slot of that name. |
| `compiler.slot-attr-layout-spread` | Unknown: whether writing `slot` through a spread keeps the child in the default slot. | `<div class="shell"><p slot="x">direct child through a spread</p></div>`: the child is kept, with the attribute. | `slot` on a direct child of a component goes through an object spread: the child stays where it is and keeps the attribute (settles the astro-03 slot rule). |
| `compiler.attr-xlink` | A namespaced SVG name (`xlink:href`) is not read as a directive. | `<svg viewBox="0 0 1 1"><use xlink:href="#a"></use></svg>` | Namespaced names are written directly. |
| `compiler.attr-spread-directive` | Assumed by astro-03: a name that collides with a directive (`set:html`) can be carried through a spread. | `<div>child</div>`: no attribute and no injected HTML. The build prints `The "set:html" directive cannot be applied dynamically`. | Changes astro-03: `set:` names cannot be carried at all. The spread drops the attribute and the build warns, so the writer drops the attribute itself and reports a gap. |
| `compiler.attr-spread-directives` | Assumed by astro-03: every directive prefix (`client:`, `is:`, `class:list`, `define:`, `transition:`, `server:`, `set:`) is inert through a spread. | `<div client:load="1" is:inline="1" class="a b" define:vars="1" transition:name="x" server:defer="1">child</div>`: `class:list` became `class`, `set:text` is absent, the other five are unchanged. | Directive prefixes: `client:`, `is:`, `define:`, `transition:` and `server:` names go through a spread and reach the output unchanged. `class:list` is rewritten to `class` and `set:text` is dropped, so those are reported as gaps. |
| `compiler.attr-at` | `@click` reaches the output unchanged. | `<button @click="open = true">a</button>` | Directive-like names of other libraries are written directly (with types.alpine). |
| `compiler.attr-colon` | `:class` reaches the output unchanged, braces in its value included. | `<div :class="{ on: open }">b</div>` | Same decision as compiler.attr-at. |
| `compiler.attr-x-on` | `x-on:click` reaches the output unchanged. | `<button x-on:click="open = false">c</button>` | Same decision as compiler.attr-at. |

### Type check

| Row | Assumed before the run | Observed | Decision |
| --- | --- | --- | --- |
| `types.generated-files` | A generated composition, its data module and the ui wrappers, written for the TanStack template (TypeScript 7.0.2), pass `astro check` under TypeScript 6.0.3 with the explicit tsconfig. | 20 files, 0 errors, 0 warnings, 1 hint. The hint is ts(6133) in `latest-models-tabs.tsx`: the type import `LatestModelsTabsValue` is never read. No other diagnostic under `src/components` or `src/data`. | Components are reused byte-for-byte (astro-09). The one diagnostic is a hint (an unused type import), which the default failing severity ignores; the verify list does not raise the severity. |
| `types.tsconfig-strict` | Extending `astro/tsconfigs/strict` (verbatimModuleSyntax, isolatedModules, allowJs) might reject generated files. | Exit 0 with the same result: 20 files, 0 errors, 0 warnings, 1 hint. | tsconfig: the preset is not needed and rejects nothing here; the template keeps explicit options, the TanStack tsconfig minus the Vite and Node types plus `jsxImportSource` and the `.astro/types.d.ts` include. |
| `types.attr-unknown` | An unknown unhyphenated attribute on a known element is a type error. | 1 error, ts(2322), rejecting `foo`. | Unknown names: an unhyphenated name outside Astro's types cannot be written directly (astro-03). |
| `types.attr-spread` | The same unknown names type-check through an object spread. | 0 errors. | Unknown names: the object spread used in TSX is also the escape in `.astro`; `element_props` keeps its shape. |
| `types.attr-hyphenated` | Hyphenated names (`foo-bar`, `data-*`, `aria-*`) are accepted on any element. | 0 errors. | Unknown names: only unhyphenated ones need the spread. |
| `types.custom-element` | A custom element takes any attribute, including `slot` on its child. | 0 errors. | No custom-elements.d.ts for `.astro` pages; astro-04 writes it only when a `.tsx` file holds a custom element. |
| `types.html-names` | Captured HTML names type-check: `class`, `for`, `tabindex="0"`, `maxlength`, `autocomplete`, a string `style` with a custom property, bare `inert` and `checked`. | 0 errors. | Attribute names: the Astro arm of `attr_name` returns the captured name; inline style is the kept declarations as a string; numeric attributes stay strings (no numeric braces). |
| `types.react-names` | React names (`className`, `htmlFor`, `tabIndex`) are type errors in `.astro`. | 2 errors, ts(2322), rejecting `className`, `tabIndex` and `htmlFor`. | Attribute names: the `className=` literal and the React name table (jsx.rs:357, :1041) branch on the syntax. |
| `types.svg-names` | SVG takes case-sensitive names in camelCase (`viewBox`, `preserveAspectRatio`) and presentation attributes in kebab-case (`stroke-width`, `fill-rule`). | 0 errors. | SVG names: written as captured; no camelCase conversion of presentation attributes on the Astro arm. |
| `types.svg-viewbox-lower` | A lowercased `viewbox` is a type error. | 1 error, ts(2322), rejecting `viewbox`. | SVG names: a case-sensitive name must be written in its SVG spelling, so the name table for the Astro arm comes from astro-jsx.d.ts (astro-03). |
| `types.svg-camel-presentation` | React's camelCase presentation names (`strokeWidth`) are type errors. | 1 error, ts(2322), rejecting `strokeWidth`. | SVG names: the React SVG table is not reused for `.astro`. |
| `types.alpine` | Directive-like names of other libraries (`@click`, `:class`, `x-on:click`) are not type errors. | 0 errors. | Directive-like names are written directly; the spread is kept for Astro's own directive prefixes. |

### Text and attribute values

| Row | Assumed before the run | Observed | Decision |
| --- | --- | --- | --- |
| `text.amp` | A bare `&` in template text is passed through; an expression and `&amp;` both give `&amp;`. | Raw: `a & b`, unescaped. Expression and `&amp;`: `a &amp; b`. | Text rule: `&amp;` and an expression are equivalent; a bare `&` is passed through unescaped, so safety depends on what follows it (see text.copy). |
| `text.copy` | A legacy reference without a semicolon (`&copy 2024`) written raw is passed through and decoded by the browser. | Raw: `&copy 2024`, passed through, which a browser shows as `© 2024` (dom.text). Expression and `&amp;`: `&amp;copy 2024`. | Text rule fixed: every `&` in template text is written as `&amp;`. The TSX rule, which escapes `&` only before a terminated reference (`entity_at`, jsx.rs:341), is not enough for `.astro`, so `jsx_text` branches. |
| `text.ampamp` | Text that is literally `&amp;` written raw is decoded to `&`. | Raw: `&amp;`, which a browser shows as `&`. Expression and `&amp;amp;`: `&amp;amp;`. | Same rule as text.copy: the `&` of literal reference text is written as `&amp;`. |
| `text.braces` | Braces written as `{'{'}` and `{'}'}`, or as numeric references, give literal braces. | Expression: `{x}`. Numeric references: `&#123;x&#125;`, kept as written. | Braces keep the TSX form; no branch. |
| `text.brace-raw` | Unknown: whether a raw brace in template text is taken as text. | Both builds exit 1 with a `CompilerError` and write no HTML: `{` gives "Unterminated regular expression", `}` gives "Unexpected token". | Both braces are always escaped: a raw `{` or `}` fails the whole build, not one page. |
| `text.lt` | `{'<'}` and `{'>'}` give `&lt;` and `&gt;`. | Both forms: `a &lt; b &gt; c`. | Angle brackets keep the TSX form; no branch. |
| `text.nbsp` | A no-break space written as the character reaches the output as the character. | Raw and expression: the U+00A0 character. `&nbsp;` is kept as the reference. | No-break space needs no reference and no expression. |
| `text.pre` | `pre` text written as one expression directly between the tags is reproduced exactly, escaped. | Expression: `<pre>line1\n  line2 &amp; &lt;b&gt;\n</pre>`. Raw text on several lines is reproduced as written. | Verbatim text is one expression directly between the tags (with whitespace.verbatim). |
| `text.textarea` | A `textarea` child expression becomes its text content. | `<textarea name="t">line1\n  line2</textarea>` | A captured `textarea` default is written as its child expression, laid out like `pre`. |
| `text.prelead` | Unknown: whether `pre` text that begins with a line break keeps it. An HTML parser drops one line break directly after the `pre` start tag, and React's server renderer writes a second one to compensate. | Written as given: `<pre>\nline1\n</pre>` and `<pre>\n\nline1\n</pre>`. In a browser the text is `line1\n` and `\nline1\n` (dom.text). | Changes astro-03: Astro writes the text as given, so the browser drops the first line break. Verbatim text that begins with a line break is written with that line break doubled (the `doubled` form gives back the captured text). |
| `text.arealead` | Unknown: the same question for a `textarea` default value. | Written as given: `\nline1` and `\n\nline1`. In a browser the values are `line1` and `\nline1` (dom.text). | Same decision as text.prelead: a `textarea` default that begins with a line break is written with it doubled. |
| `attr.amp` | A quoted value keeps `&` as written; an expression value is escaped. | Raw: `href="/x?a=1&b=2"` unescaped, `title="a &amp; b"` escaped. Expression: both escaped. | Value rule: see attr.copy. A bare `&` before a space is escaped by the compiler, before a name it is not. |
| `attr.copy` | A quoted value holding `&copy 2024` is passed through and decoded by the browser. | Raw: `href="/x?a=1&copy=2" title="&copy 2024"`, passed through. Expression: `&amp;copy` in both. | Value rule fixed: a value containing `&` is written as an expression (`name={'...'}`), which escapes it. The Astro arm of `attr_value` adds `&` to the TSX conditions (jsx.rs:421). |
| `attr.ampamp` | A quoted value that is literally `&amp;` is decoded to `&`. | Raw: `title="&amp;"`. Expression: `title="&amp;amp;"`. | Same rule as attr.copy. |
| `attr.quote` | A double quote in a value survives as `&quot;` in both forms. | Both: `title="say &quot;hi&quot;"`. | A value containing `"` stays an expression, as in TSX. |
| `attr.newline` | A newline in a value survives in both forms. | Both keep the line break inside the value. | Newline needs no Astro rule; it stays in the expression set only because the TSX arm has it. |
| `attr.brace` | A brace inside a quoted value is literal text, not an expression. | Both: `title="a{b}c"`. | Braces need no Astro rule in values; same remark as attr.newline. |
| `attr.lt` | `<` in a value survives in both forms. | Raw: `title="a&lt;b&gt;c"`. Expression: `title="a<b>c"`. Both decode to `a<b>c` (dom.attr). | `<` needs no rule in values; astro-03 may drop it from the expression set. |
| `dom.text` | In a browser every expression and `&amp;` form shows the captured characters; the raw forms of `&copy 2024` and `&amp;` do not. | Expression and `&amp;` forms show the written characters in every row. Raw `&copy 2024` shows `© 2024`; raw `&amp;` shows `&`. Leading line break: single gives `line1\n` (`pre`) and `line1` (`textarea`), doubled gives `\nline1\n` and `\nline1`. | Confirms the text rule of text.copy in a browser. |
| `dom.attr` | In a browser every expression form gives the captured value; the raw form of `&copy 2024` does not. | Expression forms give the written value in all seven rows. Raw `title="&copy 2024"` reads `© 2024` and raw `title="&amp;"` reads `&`; raw `href="/x?a=1&copy=2"` keeps `&copy=2`. | Confirms the value rule of attr.copy in a browser. |

### Whitespace

| Row | Assumed before the run | Observed | Decision |
| --- | --- | --- | --- |
| `whitespace.jsx-cases` | The emitter's layout (one node per line, `{' '}` for a boundary space) means the same in `.astro` as in TSX. | All six cases give the inner HTML the TSX means: `<a href="/a">One</a> <a href="/b">Two</a>`, `Hello <b>bold</b> world`, `<span>a</span><span>b</span>`, ` lead and trail `, `first line<br>second line`, `two words on two lines`. The same TSX rendered by Astro differs only by React's `<!-- -->` separators and `<br/>`. | `text_with_boundaries` and the whitespace-only text rule (jsx.rs:208, :1309) do not branch. |
| `whitespace.verbatim` | A `pre` whose text is an expression on its own indented line renders as in TSX. | The Astro `pre` holds `\n        line1\n  line2\n\n      `: the layout around the expression is inside it. The TSX gives `line1\n  line2\n`. | Changes the layout of verbatim text on the Astro arm (jsx.rs:1297): the line breaks and indentation around the expression reach the output inside `pre`, so the expression is written directly between the tags. |
| `whitespace.uncompressed` | The whitespace rows hold whatever `compressHTML` is set to. | With `compressHTML: false` every case keeps the line breaks and indentation of the layout; `adjacent-inline` becomes `<span>a</span>\n        <span>b</span>`. | The template must leave `compressHTML` on (the default): with it off every line break of the layout reaches the output and adjacent inline elements gain a space. The template test of astro-12 asserts it is not turned off. |
| `dom.whitespace.jsx-cases` | Each `{' '}` case built by Astro is DOM-equal to React's `renderToStaticMarkup` of the same TSX. | All six cases: the Astro markup is DOM-equal to React's rendering, and so is the TSX rendered by Astro. | Confirms whitespace.jsx-cases against React itself: no whitespace branch for collapsed text. |
| `dom.whitespace.verbatim` | The `pre` case is DOM-equal to React's rendering. | Astro markup: not equal (text `        line1\n  line2\n\n      ` against `line1\n  line2\n`). TSX rendered by Astro: equal. | Confirms whitespace.verbatim: the indented layout is not equal, the TSX rendered by Astro is. |

### Islands and hydration

| Row | Assumed before the run | Observed | Decision |
| --- | --- | --- | --- |
| `islands.wrapper` | A hydrated component is wrapped in one `astro-island` element that carries its props as an attribute. | 5 `astro-island` elements. Attribute names: `await-children`, `client`, `component-export`, `component-url`, `opts`, `prefix`, `props`, `renderer-url`, `ssr`, `uid`. `client`: load, idle, load, load, load. `props`: `{}` four times and `{"label":[0,"hydrated"]}`, attribute-escaped. | Island props must be serializable (astro-09); the structure walk treats `astro-island` as transparent (astro-08). |
| `islands.injected-siblings` | Unknown: where the hydration runtime is written. | Before the first island of the page: `style`, `script`, `script`. Before the first `client:idle` island: one `script`. Before the other three: nothing. | One directive for every island: the first island of a page is preceded, in the body, by one `style` and two `script` elements, and each further directive kind adds one `script` before its first use. Counts and structure walks expect them there, not in the head. |
| `islands.no-directive` | A React component with no directive renders static HTML with no wrapper. | 0 wrappers; the section's only child is the component's `div`. | Repeated-structure components are used with no directive (astro-09). |
| `islands.children-from-astro` | Children passed from `.astro` into a hydrated component are wrapped in an extra element. | Hydrated: the child of the component root is `astro-slot`. Static: it is the `p`. | No children are passed from `.astro` into an island (astro-09): they would sit inside an `astro-slot` element. A static component takes them with no wrapper. |
| `islands.use-id` | `useId` values could collide between islands, each being its own React root. | 5 distinct island `prefix` values; 7 distinct id prefixes over 7 rendered components. | Ids do not collide: every rendered component gets its own prefix. They differ from the TanStack build's, so astro-10 compares id references by the element they resolve to. |
| `islands.portal-server-html` | A Base UI dialog popup (a portal) is absent from the server HTML; its trigger is present. | Popup elements in the server HTML: 0. Trigger: 1. | No Astro handling: the popup exists only after hydration, as on the TanStack target. |
| `islands.script-elements` | A page with no hydrated component has no script element, even when it renders React components. | `/`: 3. `/pay`, `/text` and `/whitespace` (static React): 0. | The zero-script assertion of W2 for routes without interactive components can be exact. |
| `dom.islands.collapsible` | `client:load` and `client:idle` both hydrate a Base UI Collapsible; with no directive the trigger does nothing. | `client:load` and `client:idle`: `aria-expanded` goes `false` to `true`, the panel is visible, `aria-controls` resolves to one element. No directive: stays `false`, panel hidden, no resolving `aria-controls`. | Hydration directive: `client:load` on every interactive composition. Both work; `client:idle` adds a script and waits for an idle callback with no upper bound, and a click before hydration is lost. |
| `dom.islands.tabs` | Generated tabs whose triggers are links select on click inside an island. | `aria-selected` is `false`, `true`, `false` after a click on the second tab. | Uncontrolled tabs need no wrapper island; only controlled tabs get one (D12). |
| `dom.islands.portal` | After hydration the kept-mounted dialog popup is under `body`, outside the island, inert until the trigger is clicked. | After hydration the popup is mounted, outside the island, under `body`, inert. After the click the trigger has `aria-expanded="true"` and the popup is not inert. | Portals work from an island with no Astro handling; styles that reach the popup through its captured ancestors are the same shared gap as on TanStack. |
| `dom.islands.child-position` | A child-position selector across an island wrapper does not reach the component root. | First child of the section: `style` (first island), `script` (first `client:idle` island), `div` (no directive). The component root has the dashed outline only with no directive. | A translated selector that depends on child position across a wrapper is a reported gap: `> :first-child` matches the injected `style` or `script`, or the `astro-island`, never the component root (astro-10 counts them). |
| `dom.islands.wrapper-display` | `astro-island` and `astro-slot` are `display: contents`. | Both are `display: contents`. | The wrappers are box-less: parity names and counts them without a box (astro-10). |
| `dom.islands.console-errors` | Hydrating the islands logs no console error and no page error. | None. | Zero hydration signals is the baseline W2 asserts. |

### Head, styles and assets

| Row | Assumed before the run | Observed | Decision |
| --- | --- | --- | --- |
| `head.jsonld` | `set:html` does not escape: a JSON string holding `</script>` ends the element unless `<` is written as `\u003c`. | The escaped script holds the JSON with `\u003c` and no `<`. The raw section holds 1 leaked `p` element. | JSON-LD is written through `set:html` with every `<` as `\u003c` (astro-05). |
| `tailwind.compiled` | Tailwind 4.3.5 through `@tailwindcss/vite` scans `.astro` and `.tsx` and gives one linked stylesheet. | 1 stylesheet file, 1 `link` on the island page, 0 `style` elements in its head. `.font-bold` (used in `.astro`), `.underline` (used in `.tsx`) and the authored `.pos>:first-child` rule are in it. | Styles: one CSS entry imported in the page frontmatter and the Vite plugin, no integration package (astro-06). |
| `assets.default` | A file under `public/_astro/` lands in `dist/_astro/`, the directory Astro writes its own assets to. | The public file is at `dist/_astro/probe-asset.txt`, beside the generated JavaScript. | A capture that serves `/_astro/` shares a directory with generated assets unless `build.assets` is renamed (astro-07). |
| `assets.renamed` | With `build.assets` renamed, generated assets leave `_astro/` and the public file stays. | The public file is still at `_astro/probe-asset.txt` and is the only file there; generated JavaScript and CSS are under `_mochi/` only. | `build.assets` is set to a name absent from `public/` when the capture serves `/_astro/` (astro-07). |
| `dom.jsonld` | The escaped JSON-LD parses back to the same value in one script element; the raw one does not and leaks an element. | Escaped: parses to the value. Raw: does not parse; 1 leaked element. | Confirms head.jsonld in a browser. |

### Scale

| Row | Assumed before the run | Observed | Decision |
| --- | --- | --- | --- |
| `scale.page` | `astro check` and `astro build` accept one page of about 5,000 elements. | 5,011 elements; check and build exit 0 in all three samples. | No page splitting or check exclusion at this size; times and memory are in the dated note. |

## Measurements

Scale row: one generated page of 385 cards, 5,011 elements in the built HTML, 324,367
bytes of `.astro` source and 264,663 bytes of built HTML. Each command was run three
times; the lists are sorted, so a wall time and a memory figure in the same position are
not from the same run. Peak memory is the maximum resident set size of the command's
process as reported for the reaped child (`resourceUsage.maxRSS`, in bytes: a child that
allocated a 400 MB buffer reported 415 MB). The baseline is the same project without the
scale page (20 checked files, 9 pages).

| Project | Runtime | Command | Exit codes | Wall time, ms | Peak resident set, MB |
| --- | --- | --- | --- | --- | --- |
| baseline | Bun 1.4.4 | `astro check` | 0, 0, 0 | 1819, 2067, 2159 | 704, 744, 747 |
| baseline | Bun 1.4.4 | `astro build` | 0, 0, 0 | 2224, 2436, 3338 | 508, 645, 655 |
| with the 5,011-element page | Bun 1.4.4 | `astro check` | 0, 0, 0 | 2411, 3507, 4664 | 759, 901, 918 |
| with the 5,011-element page | Bun 1.4.4 | `astro build` | 0, 0, 0 | 3535, 5164, 6720 | 492, 519, 586 |
| with the 5,011-element page | Node v24.20.0 | `astro check` | 0, 0, 0 | 4995, 5004, 11715 | 566, 570, 597 |
| with the 5,011-element page | Node v24.20.0 | `astro build` | 0, 0, 0 | 2313, 3851, 3909 | 574, 574, 660 |

The spread inside one cell (2.4 s to 4.7 s for the same command) is the shared machine,
not the page. By medians under Bun the page adds 1.4 s and 157 MB to `astro check` and
2.7 s to `astro build`, whose median peak memory was lower with the page than without it
(519 MB against 645 MB), which is noise. What the table supports: every run exits 0, takes
single-digit seconds and stays under 1 GB, so nothing at this size calls for splitting a
page or excluding it from the check. It does not support a comparison of Bun with Node.

Hydration, one sample, files answered from disk: `client:load` 315 ms and `client:idle`
324 ms after navigation start.

## Differences from the task text

- The fixture is at `tests/fixtures/astro-probe/` (the increment's owned path), not
  `tests/fixtures/astro/scaffold/`, and the row table is this note and `expected.json`,
  not a section of `docs/semantic-conversion.md`, which this increment does not own.
- Built HTML is read with Bun's HTML tokenizer (`HTMLRewriter`) inside the probe script,
  not with `Doc::from_html`. Nothing in the crate reads the template yet, so a Rust reader
  would have been a new test binary for a script that already has to run Bun.
- The generated files come straight from `semantic::emit::emit` on the committed semantic
  fixtures, not from a full TanStack assembly of a capture. They are the same three kinds
  of file an assembly contains (composition, data module, `components/ui` wrapper).

## Not covered

- `astro dev` was not run; only `check`, `build` and `preview`.
- One browser, Chromium headless shell. The `preview` lifecycle row was observed without
  a terminal only.
- The scale page is synthetic (nested, classed cards with text, an SVG and an image). No
  captured page was used: the repository holds no third-party content.
- The one hint (`LatestModelsTabsValue` imported and never read in the generated tabs
  composition) is emitter output and was left as it is; `astro check` exits 0 with it.
- `src/astro_template` and this fixture are inside the crate package (`Cargo.toml`
  excludes neither); the lockfile is about 108 KB. Whether to exclude the fixture is for
  the increment that wires the template into the crate.
