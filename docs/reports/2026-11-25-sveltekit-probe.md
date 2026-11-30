# SvelteKit scaffold and Svelte markup-hazard probe

Date: 2026-11-25. Increment S3. Inputs for D10 (how a SvelteKit project is served) and
D22 (what happens to Svelte compiler warnings), and the rule table for the SvelteKit
markup writer.

Everything below was run on this date; nothing is carried from memory. The machine was
shared with other builds while these ran, so no timings are reported. After review, on
2026-11-28 (Darwin 27.2.0 arm64, same Bun), negative run c, the Tailwind scan and the
probe were run again; where those runs changed a statement, the text below says so.
After a second review, on 2026-11-29, a raw `data-x:y` attribute was added to the home
page and `attribute_illegal_colon` to the warning filter. The positive run, negative
runs a, a2, b and c, the static build, the adapter-bun and `mochi serve` columns of the
adapter table, the Tailwind size at a plain path and the probe were repeated on the
changed scaffold.

## What exists

| Path | Purpose |
| --- | --- |
| `src/sveltekit_template/` | Hand-written SvelteKit scaffold with its own pins and `bun.lock` |
| `src/sveltekit_template/probe/markup.test.ts` | Table-driven probe, run with `bun test --cwd src/sveltekit_template` |
| `tests/fixtures/sveltekit-probe/hazards/<id>.svelte` | One hazard input per file (95) |
| `tests/fixtures/sveltekit-probe/hazards/<id>.json` | The observed outcome for that hazard, recorded by the probe |
| `tests/fixtures/sveltekit-probe/hazards/nesting-matrix.json` | Every rejected parent and child pair over 63 tags |

Nothing in the Rust crate reads the scaffold yet; that is the writer increment's job.

## Environment

| Item | Value |
| --- | --- |
| OS | Darwin 27.0.0 arm64 |
| Bun | 1.4.4 (revision 1.4.4+38afee6c8), reports `process.version` v26.3.0 |
| Node, used only where stated | v24.20.0 |
| Static file server | `mochi serve` built from the branch base (3fa794e) |

Runtime caveat, measured: `bun --bun <bin>` works by putting a `node` shim on `PATH`.
In a sandbox that cannot write Bun's temp directory the shim is not created, and a
`#!/usr/bin/env node` bin then runs under the real Node without any message. A probe bin
printed `bun 1.4.4 v26.3.0` outside the sandbox and `node v24.20.0` inside it. All
scaffold runs below were made outside the sandbox and printed `bun 1.4.4`. The markup
probe does not depend on the shim: it starts `svelte-kit sync` and `svelte-check` from
their entry files with `process.execPath`.

## Pins

Checked against the registry on this date (`https://registry.npmjs.org/<name>/latest`).

| Package | Pinned | Registry latest | Peers that matter |
| --- | --- | --- | --- |
| `@sveltejs/kit` | 3.4.0 | 3.4.0 | vite ^8.0.12, svelte ^5.57.1, typescript ^6.0.0, vite-plugin-svelte ^7.0.0 |
| `@sveltejs/adapter-bun` | 1.0.2 | 1.0.2 | kit ^3.0.0-next.0; engines bun >=1.4.0 |
| `@sveltejs/adapter-static` | 4.0.1 | 4.0.1 | kit ^3.0.0-next.0 |
| `@sveltejs/vite-plugin-svelte` | 7.3.2 | 7.3.2 | vite ^8.0.0, svelte ^5.46.4 |
| `svelte` | 5.59.1 | 5.59.2 | none |
| `svelte-check` | 4.7.8 | 4.7.8 | svelte ^4 or ^5, typescript ^5 or ^6 |
| `vite` | 8.3.6 | 8.3.8 | same pin as `src/export_template` |
| `typescript` | 6.0.3 | 7.0.2 | 7.x is rejected, see the negative runs |
| `tailwindcss`, `@tailwindcss/vite` | 4.3.5 | 4.3.5 | vite ^5.2 to ^8 |
| `bits-ui` | 2.22.0 | 2.22.0 | svelte ^5.33.0, `@internationalized/date` ^3.8.1 |
| `@internationalized/date` | 3.12.4 | 3.12.4 | none |

`svelte` is one patch behind the registry; the pin is the one the plan names.

## Scaffold

Configuration lives in `vite.config.ts` only (no `svelte.config.js`): `tailwindcss()`,
then `sveltekit({ adapter, prerender: { crawl: false, entries }, compilerOptions:
{ warningFilter } })`. `tsconfig.json` extends `$app/tsconfig`. `src/app.html` has no
`data-sveltekit-preload-data` and no viewport meta. The root `+layout.ts` sets
`prerender = true` and `trailingSlash = 'never'`; `about/+page.ts` overrides it with
`'always'`.

The routes carry the hazards a capture has: a parent and child pair (`/docs`,
`/docs/intro`), a link to a path that was never captured (`/uncaptured`), a `#missing`
fragment link, an `<img>` without `alt`, an `xml:lang` attribute written as a spread, a
raw colon attribute (`<p data-x:y="1">`), and a trailing-slash route (`/about/`). The
warning filter lists `a11y_missing_attribute` and `attribute_illegal_colon`, the two
codes these routes raise.

Both adapters are installed so that both can be measured from one lockfile.
`MOCHI_ADAPTER=static` selects adapter-static; the default is adapter-bun. Once D10 is
decided the other adapter and the switch should be removed.

### Positive run

In a clean copy of the package (no `node_modules`, `.svelte-kit` or `build`):

| Command | Exit | Observed |
| --- | --- | --- |
| `bun install --frozen-lockfile` | 0 | lockfile unchanged |
| `bun run check` | 0 | `COMPLETED 334 FILES 0 ERRORS 0 WARNINGS 0 FILES_WITH_PROBLEMS` |
| `bun run build` | 0 | `Using @sveltejs/adapter-bun`, 72 files, 1.5M |

Prerendered HTML, adapter-bun: `build/prerendered/index.html`,
`build/prerendered/docs.html`, `build/prerendered/docs/intro.html`,
`build/prerendered/about/index.html`. The parent's file contains the parent's text once
and the child's text zero times, and the reverse holds for the child. On 2026-11-29 the
three commands gave the same rows, and `index.html` contains both `<p xml:lang="en">`
and `<p data-x:y="1">`.

With `MOCHI_ADAPTER=static` the same four files are written directly under `build/`
(`build/docs.html`, `build/about/index.html`, and so on), 22 files, 180K, and no server
code (the same on 2026-11-29). On 2026-11-25 that build also exited 0 under Node
v24.20.0 (`node node_modules/vite/bin/vite.js build`); that run was not repeated.

### Negative runs

Each starts from a clean copy with a frozen install (on 2026-11-29, a fresh copy of one
package installed with `bun install --frozen-lockfile`).

| Run | Change | Result |
| --- | --- | --- |
| a | The `prerender: { crawl: false, ... }` line removed | `bun run build` exits 1: `prerender_http_error`, `/uncaptured` was linked from `/`, `404 GET /uncaptured`. No HTML is written. |
| a2 | As a, and the `/uncaptured` link removed too | `bun run build` exits 1: `prerender_missing_id`, links to `/#missing` but no element with `id="missing"` on `/`. |
| b | `typescript` set to 7.0.2 | `bun install --frozen-lockfile` exits 1 (lockfile is frozen). A plain `bun install` exits 0 and prints no peer warning. `bun run check` and `bun run build` then both exit 1 with `typescript_compiler_api_missing`: "TypeScript 7.0.2 does not provide the JavaScript compiler API required by SvelteKit. Install `typescript@^6.0.0`." (followed by a hint to install TypeScript 7 separately as `@typescript/native`) |
| c1 | The `compilerOptions: { warningFilter }` line removed | `bun run check` exits 1 with two warnings and no error: `a11y_missing_attribute` on the `<img>` (14:1) and `attribute_illegal_colon` on the `data-x:y` (16:4). `bun run build` still exits 0 and prints both. |
| c4 | The filter kept, `attribute_illegal_colon` taken out of it | `bun run check` exits 1: one warning, `attribute_illegal_colon` at 16:4. |
| cx | As c1, and the spread replaced by a raw `<p xml:lang="en">` | `bun run check` exits 1: the same two warnings and one type error at 15:4 (`'"xml:lang"' does not exist in type 'HTMLProps<"p", ...>'`). `xml:lang` itself raises no colon warning. |

Runs a, a2, b, c1, c4 and cx above are from 2026-11-29, on the scaffold with
`data-x:y`; a, a2 and b gave the same result on 2026-11-25. The three negative runs fail
as predicted.

Before 2026-11-29 the scaffold's only colon name was `xml:lang`, and c1 raised the a11y
warning alone. Svelte 5.59.1 warns `attribute_illegal_colon` only for names that contain
`:` and do not start with `xmlns:`, `xlink:` or `xml:` (`validate_attribute_name` in
`svelte/src/compiler/phases/2-analyze/visitors/shared/attribute.js`), and a spread never
warns. The previous version of this note said the scaffold could not carry another raw
colon name and still pass the positive check, because `svelte-check` reports TS2353 for
it. That was wrong. These runs, each the committed scaffold with one line appended to the
home page and the committed filter, show which names are type errors:

| Appended element | `bun run check` |
| --- | --- |
| nothing (the positive run; the page already has `<p data-x:y="1">`) | exit 0, 0 errors |
| `<p x-on:click="go()">` | exit 1, one error at the element: `"x-on:click"` does not exist |
| `<p foo="1" bar="2">` | exit 1, one error, for `foo` only |
| `<p xml:lang="en" x-on:click="go()">` | exit 1, one error, for `xml:lang` only |
| `<p x-on:click="go()" xml:lang="en">` | exit 1, one error, for `x-on:click` only |
| `<my-widget x-on:click="go()" foo="1">` | exit 0, 0 errors |

So the TS2353 ("Object literal may only specify known properties") applies to unknown
names, colon or not, on known HTML elements, and it is reported once per element, for
the first unknown name. `data-*` names, colon included, and any name on a custom element
are not type errors. In the earlier runs c2 and c3 (before 2026-11-29, `x-on:click` added
to the raw `<p xml:lang="en">`), the single type error was `xml:lang`'s; it hid the one
`x-on:click` would raise on its own.

Two things the predictions did not say:

- With `crawl: false` neither the uncaptured link nor the missing fragment is checked;
  the positive build passes with both present.
- A warning never fails `vite build`. Only `svelte-check --fail-on-warnings` does, and
  the type error in cx is an error that no warning filter can remove.

### Other scaffold measurements

- `#lib/*` (package.json `imports`): `import { label } from '#lib/label.ts'` passes check
  and build, and the prerendered page contains the value. Without the extension
  (`'#lib/label'`) the build still exits 0 but `bun run check` exits 1 with one error. A
  writer must emit the extension.
- Tailwind scans the whole package, not only `@source "./"`: the built CSS has the
  utilities `.static` (the word appears in `vite.config.ts`), `.contents`
  (`src/app.html`), `.underline` (the home page), and `.table` and `.filter` from
  `probe/markup.test.ts`. Deleting `probe/` and rebuilding leaves
  `.static .contents .underline`. The probe directory is not part of a generated project,
  but any word in any scanned file can become a utility.
- Where the package is built changes the CSS (measured 2026-11-28, each a fresh copy of
  the package with a frozen install and `bun run build`; utilities checked:
  `underline static contents table filter`):

  | Location | `@source` in `app.css` | Built CSS | Utilities found |
  | --- | --- | --- | --- |
  | `$TMPDIR/.../plain/pkg`, no ignore file above | `"./"` (committed) | 1,621 bytes, also on 2026-11-29 with `data-x:y` | all five |
  | `$TMPDIR/.../ignored/pkg`, parent `.gitignore` is `*`, no git repo | `"./"` | 106 bytes | none, not even `.underline` |
  | same | `"./**/*.{svelte,html}"` | 141 bytes | `.contents` only (`src/app.html`, not `src/routes/+page.svelte`) |
  | same | `"./routes/*.svelte"` | 156 bytes | `.underline` |
  | same | `"./routes/+page.svelte"` | 156 bytes | `.underline` |
  | `<worktree>/.mochi/twcheck/pkg`, inside the repo, where `/.mochi/` is ignored | `"./"` | 42,406 bytes | all five, among 532 utility selectors |

  So a `.gitignore` in any parent directory decides what is scanned, even outside a git
  repository. The Tailwind docs say explicitly registered sources are scanned although
  ignored (https://tailwindcss.com/docs/detecting-classes-in-source-files, "Explicitly
  registering sources"). Measured with 4.3.5, that holds for a named file and for a glob
  over files directly in a named directory. It does not hold for a directory source or for
  files found through `**` below the glob's base. Inside the repo's ignored `.mochi/` the
  result goes the other way: about 25 times more CSS than at a plain path. Which extra
  files were scanned was not established. The TanStack template uses the same header
  form (`@source "../"`); it was not measured here.
- `bun run dev` answers `/docs` 200, `/docs/` 308 to `/docs`, `/about` 308 to `/about/`,
  `/about/` 200, `/uncaptured` 404: the same shape as the adapter-bun server.

## Adapters: trailing slash and 404

Each server was bound to 127.0.0.1 on a high port, probed with `curl` (no redirects
followed) and stopped. A cell is status, then the redirect target or which page's text
came back. On 2026-11-29 the adapter-bun and `mochi serve` columns were measured again on
the changed scaffold (ports 47311 and 47312, both stopped afterwards) and every cell was
the same, including the 1794-byte 404 page; the `vite preview` column and the
`fallback` build were not repeated.

| Path | adapter-bun, `bun ./build` | adapter-static, `mochi serve build` | static build, `vite preview` |
| --- | --- | --- | --- |
| `/` | 200 home | 200 home | 200 home |
| `/index.html` | 404 | 200 home | 200 home |
| `/docs` | 200 docs | 404 | 200 docs |
| `/docs/` | 308 to `/docs` | 404 | 308 to `/docs` |
| `/docs.html` | 404 | 200 docs | 200 docs |
| `/docs/intro` | 200 intro | 404 | 200 intro |
| `/docs/intro/` | 308 to `/docs/intro` | 404 | 308 to `/docs/intro` |
| `/docs/intro.html` | 404 | 200 intro | 200 intro |
| `/about` | 308 to `/about/` | 200 about | 308 to `/about/` |
| `/about/` | 200 about | 200 about | 200 about |
| `/about/index.html` | 404 | 200 about | 200 about |
| `/uncaptured` | 404, error page | 404, empty | 404, error page |
| `/uncaptured/` | 404, error page | 404, empty | 404, error page |
| `/docs/missing` | 404, error page | 404, empty | 404, error page |
| `/_app/version.json` | 200 | 200 | 200 |
| `/_app/immutable/missing.js` | 404, 9 bytes | 404, empty | 404, 9 bytes |

The 404 response:

- adapter-bun: status 404, `Content-Type: text/html`, header `x-sveltekit-page: true`,
  1794 bytes. The body is the `app.html` shell with `+error.svelte` rendered on the
  server: `<h1>404</h1> <p>Not Found</p>`.
- adapter-static under `mochi serve`: status 404, `content-length: 0`, no content type.
- adapter-static with `adapterStatic({ fallback: '404.html' })`: the build adds
  `build/404.html`, 1293 bytes, an empty shell (`<div style="display: contents">` with
  nothing rendered, no "Not Found" text; the error page would be drawn by the client).
  `mochi serve` does not use it: the table column is unchanged and the 404 is still
  empty.

What this means for D10:

- adapter-bun reproduces a per-route trailing slash: the captured form answers 200 and
  the other form is a 308 to it. Its 404 is a rendered page with the right status.
- adapter-static writes `trailingSlash = 'never'` routes as `docs.html` and
  `docs/intro.html`. `mochi serve` maps a directory only to its `index.html`, so every
  such route is a 404 through the harness's directory mode, and the parent of a
  parent and child pair is hidden behind the child's directory. Only
  `trailingSlash = 'always'` routes (`about/index.html`) are reachable, and they answer
  200 at both forms, so the slash is not distinguished.
- So "a fully prerendered project needs no server" holds for the build output, and does
  not hold for serving it with the current `mochi serve`. Choosing adapter-static means
  either teaching the static server `/x` to `x.html` or forcing every route to
  `'always'` and recording the lost distinction as a gap.

## Markup probe

```
bun install --cwd src/sveltekit_template --frozen-lockfile
bun test --cwd src/sveltekit_template                        # compare, 97 tests
MOCHI_PROBE_RECORD=1 bun test --cwd src/sveltekit_template   # re-record after a reviewed change
```

For each hazard the probe compiles the source with `svelte/compiler` 5.59.1 for the
server and for the client, renders the server module with `svelte/server`, and runs one
`svelte-check` pass (TypeScript 6.0.3) over all hazards with an empty Svelte config, so
the scaffold's warning filter does not hide anything. The snapshot holds the hazard's
source, the error or warnings with line and message, the rendered `head` and `body`, the
component CSS, and the `svelte-check` diagnostics. A separate test fails on any `.json`
with no matching `.svelte` (the nesting matrix aside); record mode deletes such files.

Observed on 2026-11-25: 96 pass from a clean state; re-recording changes no file;
editing one snapshot and deleting another makes exactly those two tests fail. Server and
client compile outcomes are identical for all 95 hazards, and `svelte-check` reports no
Svelte diagnostic that the compiler did not.

Observed on 2026-11-28, after the source was added to the snapshots: re-recording added
only the `source` field. With it removed, every snapshot is identical to the earlier
one; `source` equals the `.svelte` file for all 95; `nesting-matrix.json` is byte for
byte unchanged. Compare then gives 97 pass, and a second compare gives 97 pass again.
Two mutations the earlier probe missed are now caught:

- Replacing `whitespace-inline-leading.svelte` with `<p>foo<span>- bar</span></p>`,
  whose output is the same, fails exactly that test: 96 pass, 1 fail. Against the
  earlier probe, the review measured 96 pass for the same edit.
- A copied `orphan-hazard.json` with no `.svelte` fails `no snapshot without a hazard`:
  96 pass, 1 fail. `MOCHI_PROBE_RECORD=1` then deletes the file and passes 97.

### The two cases from the docs

- `<p>foo<span> - bar</span></p>` renders `<p>foo<span>- bar</span></p>`, as the
  migration guide says (https://svelte.dev/docs/svelte/v5-migration-guide, "Whitespace
  handling changed"). Reproduced.
- `<p><div></div></p>` is a compile error, but the code is
  `element_invalid_closing_tag_autoclosed`, not `node_invalid_placement`. The docs list
  `<p>hello <div>world</div></p>` under `node_invalid_placement`
  (https://svelte.dev/docs/svelte/compiler-errors); at 5.59.1 that exact source also
  reports `element_invalid_closing_tag_autoclosed`, because the parser sees the `</p>`
  after the `<div>` has already closed the paragraph. `node_invalid_placement` is what
  the same nesting gives through an intermediate element (`<p><span><div>`). The
  markup is rejected either way; a writer must key on "error", not on one code.

### Outcome per hazard

Compile is the server compile. "throws" is a module that compiled and failed when
rendered. Type errors are `svelte-check` diagnostics from TypeScript; errors that only
repeat the compile error are left out.

| Hazard | Compile | Render | Type errors |
| --- | --- | --- | --- |
| `a11y-aria` | ok; 11 warning codes | rendered | TS2322 |
| `a11y-common` | ok; 24 warning codes | rendered | TS2322, TS2353 |
| `attribute-name-at` | error `attribute_invalid_name` | - | TS2353 |
| `attribute-name-colon-leading` | ok; `attribute_illegal_colon` | rendered | TS2353 |
| `attribute-name-colon` | ok; `attribute_illegal_colon` | rendered | TS2353 |
| `attribute-name-directive-animate` | error `directive_invalid_value` | - | - |
| `attribute-name-directive-bind` | error `directive_invalid_value` | - | - |
| `attribute-name-directive-class` | error `directive_invalid_value` | - | - |
| `attribute-name-directive-let` | error `directive_invalid_value` | - | - |
| `attribute-name-directive-on` | error `directive_invalid_value` | - | - |
| `attribute-name-directive-style` | ok | rendered | - |
| `attribute-name-directive-transition` | error `directive_invalid_value` | - | - |
| `attribute-name-directive-use` | error `directive_invalid_value` | - | - |
| `attribute-name-duplicate` | error `attribute_duplicate` | - | - |
| `attribute-name-event-inline` | error `attribute_invalid_event_handler` | - | TS2322 |
| `attribute-name-punctuation` | error `attribute_invalid_name` | - | TS2353 |
| `attribute-name-spread-directive` | ok | rendered | TS2345 |
| `attribute-name-spread-loose` | ok | rendered | - |
| `attribute-name-spread` | ok | rendered | - |
| `attribute-name-unknown` | ok; `a11y_unknown_aria_attribute` | rendered | TS2353 |
| `attribute-name-xml-namespace` | ok | rendered | TS2353 |
| `attribute-value-brace-entity` | ok | rendered | - |
| `attribute-value-brace-expression` | ok | rendered | - |
| `attribute-value-brace-literal` | ok | rendered | - |
| `attribute-value-empty` | ok; `a11y_invalid_attribute` | rendered | - |
| `attribute-value-entities` | ok | rendered | - |
| `attribute-value-json` | error `expected_token` | - | - |
| `attribute-value-newline` | ok | rendered | - |
| `attribute-value-quotes` | ok | rendered | - |
| `element-body` | ok | rendered | - |
| `element-comment` | ok | rendered | - |
| `element-custom` | ok; `attribute_avoid_is` | rendered | - |
| `element-head-children` | ok | rendered | - |
| `element-mathml` | ok | rendered | - |
| `element-noscript` | ok | rendered | - |
| `element-script-head` | ok | rendered | - |
| `element-script-nested` | ok | rendered | - |
| `element-script-top-level` | error `js_parse_error` | - | TS1005, TS2695 |
| `element-self-closing-non-void` | ok; `element_invalid_self_closing_tag` | rendered | - |
| `element-slot` | ok | rendered | TS1005, TS1128, TS1135, TS2304 |
| `element-style-head` | ok | rendered | - |
| `element-style-nested` | ok | rendered | - |
| `element-style-top-level` | ok; `css_unused_selector` | rendered | - |
| `element-svg-camelcase` | ok | rendered | - |
| `element-svg-title` | ok; `a11y_consider_explicit_label` | rendered | - |
| `element-tag-colon` | error `tag_invalid_name` | - | - |
| `element-template` | ok | rendered | - |
| `element-void-closing-tag` | error `void_element_invalid_content` | - | - |
| `nesting-a-a` | error `node_invalid_placement` | - | - |
| `nesting-a-div-a` | error `node_invalid_placement` | - | - |
| `nesting-button-button` | error `node_invalid_placement` | - | - |
| `nesting-custom-element-reset` | error `node_invalid_placement` | - | - |
| `nesting-dl-reset` | ok | rendered | - |
| `nesting-form-form` | error `node_invalid_placement` | - | - |
| `nesting-heading-heading` | error `node_invalid_placement` | - | - |
| `nesting-interactive` | ok | rendered | - |
| `nesting-li-li` | error `element_invalid_closing_tag_autoclosed` | - | - |
| `nesting-option-content` | ok | rendered | - |
| `nesting-p-div-dynamic` | ok | rendered | - |
| `nesting-p-div-html` | ok | rendered | - |
| `nesting-p-div` | error `element_invalid_closing_tag_autoclosed` | - | - |
| `nesting-p-span-div` | error `node_invalid_placement` | - | - |
| `nesting-select-children` | ok | rendered | - |
| `nesting-table-sections` | ok | rendered | - |
| `nesting-table-tr` | error `node_invalid_placement` | - | - |
| `nesting-tr-div` | error `node_invalid_placement` | - | - |
| `special-autofocus` | ok; `a11y_autofocus` | rendered | - |
| `special-boolean` | ok | rendered | TS2322 |
| `special-checked` | ok | rendered | TS2322 |
| `special-media` | ok | rendered | - |
| `special-select` | ok | rendered | - |
| `special-srcset` | ok | rendered | - |
| `special-style-attribute` | ok | rendered | - |
| `special-textarea-value` | ok | rendered | - |
| `special-value` | ok | rendered | - |
| `text-brace-entity` | ok | rendered | - |
| `text-brace-expression` | ok | rendered | - |
| `text-brace-identifier` | ok | throws: name is not defined | - |
| `text-brace-json` | error `expected_token` | - | - |
| `text-brace-literal` | ok | rendered | - |
| `text-brace-mustache` | error `js_parse_error` | - | - |
| `text-brace-unbalanced` | error `js_parse_error` | - | - |
| `text-entities` | ok | rendered | - |
| `text-html-tag` | ok | rendered | - |
| `text-template-chars` | ok | rendered | - |
| `whitespace-block-siblings` | ok | rendered | - |
| `whitespace-entity-spaces` | ok | rendered | - |
| `whitespace-expression-space` | ok | rendered | - |
| `whitespace-inline-leading` | ok | rendered | - |
| `whitespace-inline-siblings` | ok | rendered | - |
| `whitespace-only-content` | ok | rendered | - |
| `whitespace-pre` | ok | rendered | - |
| `whitespace-preserve-option` | ok | rendered | - |
| `whitespace-tag-edges` | ok | rendered | - |
| `whitespace-textarea` | ok | rendered | - |

Of the 95: 29 are compile errors, 11 compile with at least one warning, 55 compile
clean, and one of those throws at render.

### Rules a writer has to follow

Each line is what the snapshot of the named hazard shows.

Whitespace

- Whitespace at the start and end of an element's content is removed, and whitespace
  between nodes collapses to one space: `<p> lead <b> inner </b> trail </p>` becomes
  `<p>lead <b>inner</b> trail</p>` (`whitespace-tag-edges`). Newlines between block
  siblings become one space (`whitespace-block-siblings`).
- An element holding only whitespace becomes empty: `<span> </span>` becomes
  `<span></span>` (`whitespace-only-content`).
- `&#32;` and `&#x20;` at an edge are trimmed like a literal space; `&nbsp;` is kept
  (`whitespace-entity-spaces`). `{' '}` is kept (`whitespace-expression-space`).
- `pre` and `textarea` content is kept as written (`whitespace-pre`,
  `whitespace-textarea`).
- `<svelte:options preserveWhitespace />` keeps all of it and adds a leading
  `<!---->` and newline (`whitespace-preserve-option`).
- `{@html '...'}` inserts its string untouched (`text-html-tag`).

Text

- `{` starts an expression. `{ 1 + 1 }` renders `2`; `{name}` compiles and throws when
  rendered; `{"a": 1}`, `{{ user.name }}` and an unbalanced `{` are compile errors.
- Literal braces survive as `{'{'}` and `{'}'}` or as `&#123;`, `&#125;`, `&lbrace;`,
  `&rbrace;` (`text-brace-literal`, `text-brace-entity`).
- Entities are decoded and only `&` and `<` are escaped again: `&gt;`, `&quot;` and
  `&apos;` come out as the bare character, `&nbsp;` as U+00A0, `AT&T` as `AT&amp;T`, and
  `&notanentity;` as `¬anentity;` (`text-entities`).
- `$`, backticks and backslashes pass through (`text-template-chars`).

Attribute values

- `{` in a quoted value is also an expression: `title="Use {1 + 1} here"` renders
  `Use 2 here` and `data-tpl="${2 * 3}"` renders `$6`
  (`attribute-value-brace-expression`). JSON in a `data-*` attribute is the compile
  error `expected_token` (`attribute-value-json`).
- Safe forms: a string expression, `data-state={'{"open":true}'}`, or entity-encoded
  braces. Both render the JSON with `&quot;` (`attribute-value-brace-literal`,
  `attribute-value-brace-entity`).
- `class=""` is dropped; `id=""`, `title=""`, `data-x=""`, `href=""`, `alt=""` and
  `style=""` are kept (`attribute-value-empty`, `special-style-attribute`).
- A `class` value is whitespace-normalised (`"a\n  b   c "` becomes `"a b c"`) and
  newlines in `style` collapse; `title` keeps its newline and padding
  (`attribute-value-newline`).
- Single-quoted and unquoted values come out double-quoted, with `"` as `&quot;`
  (`attribute-value-quotes`).

Attribute names

- A name with `:` compiles with the warning `attribute_illegal_colon`, except
  `xml:lang`, `xml:space`, `xmlns:xlink` and `xlink:href`, which do not warn
  (`attribute-name-colon`, `attribute-name-xml-namespace`). `svelte-check` still
  reports TS2353 for `xml:lang`. `data-x:y` warns and is not a type error (scaffold run
  c1).
- Svelte directive prefixes with a string value (`on:`, `bind:`, `class:`, `use:`,
  `transition:`, `animate:`, `let:`) are the compile error `directive_invalid_value`.
  `style:color="red"` compiles and renders `style="color: red;"`.
- `@click`, `(click)`, `[prop]`, `*ngIf`, `#ref` are the compile error
  `attribute_invalid_name`. `onclick="..."` is `attribute_invalid_event_handler`. A
  repeated name is `attribute_duplicate`.
- Unknown names (`foo`, `x-data`, `v-cloak`, `_ngcontent-*`, `ng-reflect-*`, `nonce`,
  `aria-foo`) compile, and `svelte-check` reports TS2353 for each; the hazard has one
  name per element, and TS2353 is reported only for the first unknown name of an
  element (scaffold runs above). `data-*`, `itemprop`, `popover` and `inert` are
  accepted (`attribute-name-unknown`). Names on a custom element are not type-checked
  (`element-custom`, and the `<my-widget>` run above).
- A spread of an object literal, `{...{ 'xml:lang': 'en', '@click': '...' }}`, renders
  every name unchanged with no warning and no type error (`attribute-name-spread`). The
  exceptions are `on:click` and `onclick` keys: both are dropped from the server HTML
  and are TS2345 (`attribute-name-spread-directive`). A spread typed
  `Record<string, unknown>` has no diagnostics (`attribute-name-spread-loose`).

Special attributes

- Boolean attributes render as `name=""` (`muted`, `autoplay`, `open`, `disabled`,
  `hidden`, `inert`, `checked`, `selected`). `checked="checked"` is kept as written.
  `checked=""`, `checked="checked"` and `disabled=""` are TS2322 under `svelte-check`
  (string where a boolean is expected); the bare form is not.
- `<select value="b">` loses the attribute and the matching `<option>` gains
  `selected=""` (`special-select`). `<textarea value="x">` becomes
  `<textarea>x</textarea>` (`special-textarea-value`). `value` on `input`, `progress`,
  `li` and `button` is kept.
- `autofocus` warns `a11y_autofocus`. `srcset`, `sizes`, `loading`, `decoding` and
  `fetchpriority` pass through.

Elements

- `<div />` and other non-void self-closing HTML elements compile with the warning
  `element_invalid_self_closing_tag` and render as an open and close pair; SVG children
  written `<path />` do not warn. `<br></br>` is the compile error
  `void_element_invalid_content`. A tag name with a colon (`<o:p>`) is
  `tag_invalid_name`.
- HTML comments, conditional comments included, are dropped (`element-comment`).
- A top-level `<script type="application/ld+json">` is parsed as the component script
  and fails with `js_parse_error`. The same element inside another element or inside
  `<svelte:head>` is emitted verbatim (`element-script-nested`, `element-script-head`).
- A top-level `<style>` is component-scoped: the class gains a hash
  (`class="a svelte-1ytlhhj"`), unused selectors are commented out with the warning
  `css_unused_selector`, and the rules leave the markup. Inside an element or
  `<svelte:head>` it is emitted verbatim.
- In `<svelte:head>` the `<title>` is moved after the other children
  (`element-head-children`).
- SVG camelCase tags and attributes, MathML, `<template>`, `<noscript>` and custom
  elements render unchanged. `is="..."` warns `attribute_avoid_is`. A `<slot>` inside a
  declarative shadow root compiles and renders, but `svelte-check` reports parse-level
  type errors for it (`element-slot`).

Nesting

- `nesting-matrix.json` holds every rejected pair over 63 tags: 1191 direct pairs under
  51 parents, and 77 pairs that are still rejected through a `<span>` under 16 parents.
- Direct rejections come with two codes. `element_invalid_closing_tag_autoclosed` is
  given where the child auto-closes the parent: a block element in `p`; `li` in `li`;
  `dd` or `dt` in either; `option` or `optgroup` in `option`; `optgroup` in `optgroup`;
  `rp` or `rt` in either; table sections, rows and cells in each other. Everything else
  is `node_invalid_placement`.
- Through a `<span>` the rejected pairs are: `a` in `a`, `button` in `button`, `form` in
  `form`, any heading in any heading, block elements in `p`, `dd` or `dt` in either,
  `option` or `optgroup` in `option`, `optgroup` in `optgroup`, `rp` or `rt` in either.
- `<table><tr>` without a `<tbody>` is rejected; a table with explicit sections is
  accepted. `<tr>` anywhere outside a table section is rejected.
- Not rejected: `button` in `a`, `a` in `button`, `label` in `label`
  (`nesting-interactive`); `b`, `img`, and `div` inside `option` or `select`
  (`nesting-option-content`, `nesting-select-children`); a nested `dl`.
- `{@html}` and `<svelte:element this={'div'}>` skip the check: both put a `<div>`
  inside a `<p>` (`nesting-p-div-html`, `nesting-p-div-dynamic`).

## Warning codes for D22

The compiler docs list 81 warning codes, 42 of them `a11y_*`
(https://svelte.dev/docs/svelte/compiler-warnings, fetched on this date). The hazards
raise 40 distinct codes.

Not accessibility (4), with the number of occurrences across the hazards:
`attribute_illegal_colon` (8), `element_invalid_self_closing_tag` (5),
`css_unused_selector` (2), `attribute_avoid_is` (1).

Accessibility (36 of 42): `a11y_accesskey`, `a11y_aria_activedescendant_has_tabindex`,
`a11y_aria_attributes`, `a11y_autocomplete_valid`, `a11y_autofocus`,
`a11y_consider_explicit_label`, `a11y_distracting_elements`, `a11y_figcaption_index`,
`a11y_figcaption_parent`, `a11y_hidden`, `a11y_img_redundant_alt`,
`a11y_incorrect_aria_attribute_type`, `a11y_incorrect_aria_attribute_type_boolean`,
`a11y_incorrect_aria_attribute_type_idlist`,
`a11y_incorrect_aria_attribute_type_integer`,
`a11y_incorrect_aria_attribute_type_token`,
`a11y_incorrect_aria_attribute_type_tokenlist`,
`a11y_incorrect_aria_attribute_type_tristate`, `a11y_invalid_attribute`,
`a11y_label_has_associated_control`, `a11y_media_has_caption`, `a11y_misplaced_role`,
`a11y_misplaced_scope`, `a11y_missing_attribute`, `a11y_missing_content`,
`a11y_no_abstract_role`, `a11y_no_interactive_element_to_noninteractive_role`,
`a11y_no_noninteractive_element_to_interactive_role`,
`a11y_no_noninteractive_tabindex`, `a11y_no_redundant_roles`, `a11y_positive_tabindex`,
`a11y_role_has_required_aria_props`, `a11y_role_supports_aria_props`,
`a11y_role_supports_aria_props_implicit`, `a11y_unknown_aria_attribute`,
`a11y_unknown_role`.

Accessibility codes the hazards did not raise (6): `a11y_click_events_have_key_events`,
`a11y_interactive_supports_focus`, `a11y_mouse_events_have_key_events`,
`a11y_no_noninteractive_element_interactions`, `a11y_no_static_element_interactions`,
`a11y_incorrect_aria_attribute_type_id`. The first five are about event handlers; a
handler written as a string is a compile error here, so they were not reachable with
static markup in this probe. The last was not raised by `aria-errormessage=""`.

What the measurements say about the three options:

- An ignore list works through `compilerOptions.warningFilter` in `vite.config.ts`, and
  `svelte-check` honours it: the scaffold lists `a11y_missing_attribute` and
  `attribute_illegal_colon`, and runs c1 and c4 show the check failing as soon as the
  filter is dropped or a raised code is missing from it. A list covering static captured
  markup would need at least the 40 codes
  above. 40 is what this hazard set raised, a measured lower bound, not a maximum.
- The plan's carried D22 evidence, "a warning on any attribute containing a colon", is
  too broad. Names starting with `xml:`, `xlink:` or `xmlns:` are exempt and raise no
  warning (`attribute-name-xml-namespace`, run cx). Only other colon names warn
  (`attribute-name-colon`, `attribute-name-colon-leading`, run c1).
- Warnings are not the only thing `svelte-check` reports. Unknown attribute names on a
  known HTML element, colon names among them, and string-valued boolean attributes are
  TypeScript errors (TS2353, TS2322), which no warning filter touches. TS2353 is
  reported once per element, so one error can stand for several names. `data-*` names,
  colon included, and names on custom elements are not type errors. Only the names that
  are need the spread form, or a different check policy, whichever option is chosen for
  warnings.
- `vite build` never fails on a warning, so "do not fail on warnings; count them" is
  what the build already does.

## Not done here

- The probe is not wired into CI: `.github/workflows/ci.yml` is outside this
  increment's files. It needs `bun install --cwd src/sveltekit_template
  --frozen-lockfile` before `bun test --cwd src/sveltekit_template`.
- `src/sveltekit_template/**` and the hazard fixtures (144,226 bytes since the source
  was added to each snapshot) are inside the crate's package set until `Cargo.toml`'s
  `exclude` says otherwise. No Rust code reads them.
- No browser was involved. Server HTML is what `svelte/server` returns; how a browser
  parses that HTML, and hydration, were not measured.
