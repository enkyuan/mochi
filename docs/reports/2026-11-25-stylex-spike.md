# StyleX build spike on the template stack

Measured 2026-11-25 at `3fa794e` on macOS 27.0.1 (arm64), on a machine shared with seven
other agent sessions, so the build timings Vite printed are not quoted. Fixture:
`tests/fixtures/stylex-spike/`. Every command and failing variant below was run a second
time the same day from a clean checkout of the fixture commit (`25e06de`) with an empty
package cache, with the same results.

**Result: StyleX 0.19.2 builds, serves and hydrates on the template's TanStack Start +
Vite 8 stack with documented options only.** The first HTML response links a stylesheet
that holds the StyleX rules, and the probe element's computed style with JavaScript
disabled equals the style module's values, in the production build and on the dev server.
TanStack Start therefore qualifies as the first StyleX cell; which cells are attempted is
still decision D13. The PostCSS fallback and the Next.js run were for the failure case and
were not run.

Two things have to be right for that result, and both failed before they were fixed:
the dev server needs its virtual stylesheet linked from the root route, and the layer
order has to be declared (`useCSSLayers: { before: [...] }`), because the dev server and
the build put the two stylesheets in opposite orders.

## Versions

| Package | Version | Source |
| --- | --- | --- |
| bun | 1.4.4 | `src/export_template/.bun-version` |
| vite | 8.3.6 | template pin |
| @tanstack/react-start | 1.169.5 | template pin |
| @tanstack/react-router | 1.170.46 | template pin |
| nitro | 3.0.261103-rc | template pin |
| react, react-dom | 19.3.1 | template pin |
| @vitejs/plugin-react | 6.2.1 | template pin |
| typescript | 7.0.2 | template pin |
| @stylexjs/stylex | 0.19.2 | <https://registry.npmjs.org/@stylexjs/stylex/latest> |
| @stylexjs/unplugin | 0.19.2 | <https://registry.npmjs.org/@stylexjs/unplugin/latest> |
| unplugin | 2.3.11 | peer of @stylexjs/unplugin (`^2.3.11`) |
| lightningcss | 1.33.0 | resolved; shared by Vite and @stylexjs/unplugin |
| browserslist / caniuse-lite | 4.29.5 / 1.0.30001823 | resolved |
| Chromium (headless shell) | 158.0.8127.18 | Playwright cache, playwright-core 1.65.0 |

The fixture's `bun.lock` started as a copy of `src/export_template/bun.lock`, and
`bun install` then added and removed entries. Comparing the package entries of the two
files (203 in the template, 175 in the fixture): 160 are identical. The other 15 fixture
entries are 12 new packages (the four StyleX packages, four Babel helper and syntax
plugins, `styleq`, `postcss-value-parser`, `@dual-bundle/import-meta-resolve`, `acorn`)
and three entries for packages that now exist in two versions or moved: `unplugin` is
2.3.11 at the top level for StyleX, the template's 3.7.0 is kept nested for
`@tanstack/router-plugin` (which asks for `^3.5.0`), and `magic-string` 0.30.21 moved up
from under `@tanstack/router-generator`. 43 template entries are gone: Tailwind, Base UI,
Motion, `style-to-object` and their dependencies, which the fixture does not use;
`magic-string` 1.4.5 is one of them, wanted only by `@tailwindcss/node`. No package the
template stack uses changed version.

Carried claims, re-checked today:

* The StyleX site has installation guides for Next.js, Bun, Vite + React, Vite + RSC,
  React Router (RSC), SvelteKit, RedwoodSDK and Waku. There is none for TanStack Start or
  Astro (navigation of <https://stylexjs.com/docs/learn/installation/vite>).
* Upstream examples pin `"vite": "^7.3.7"` (`examples/example-vite-react/package.json`
  and `examples/example-react-router/package.json` in `facebook/stylex`, branch `main`).
  The examples directory has 15 entries and none is for TanStack Start or Astro.

## What the fixture is

* `vite.config.ts`: the template's plugin list with `stylex.vite(...)` in the slot the
  template gives `tailwindcss()`:
  `[stylex.vite({ useCSSLayers: { before: ['reset'] } }), tanstackStart(), nitro({ preset: 'bun' }), react()]`.
* `src/styles/probe.ts`: the hand-written style module. One `stylex.create` with a plain
  color, a length, a `:hover` value, an `@media` value, a value that reads a custom
  property defined in the global stylesheet, and a property the global reset also sets.
* `src/styles/global.css`: the one CSS file, imported by the root route. It defines the
  custom property and a reset inside `@layer reset`.
* `src/routes/__root.tsx`: links `/virtual:stylex.css` through the route's `head().links`
  when `import.meta.env.DEV`, and imports `virtual:stylex:runtime` in an effect. Both are
  what the Vite guide describes for a setup whose entry is a component, not an HTML file.
* `browser-check.ts`: the browser check. It reuses `launch` and `loadPlaywright` from
  `benchmarks/src/parity/driver.ts`.

## Commands and observed results

All from `tests/fixtures/stylex-spike/`, after deleting `node_modules`, `.output`,
`.mochi`, `.tanstack` and `src/routeTree.gen.ts`.

| Command | Observed |
| --- | --- |
| `BUN_INSTALL_CACHE_DIR="$TMPDIR/x1-bun-cache" bun install --frozen-lockfile` | exit 0, 132 packages installed. The cache variable is only there because the sandbox cannot write to `~/.bun/install/cache`. |
| `bun run build` | exit 0. Client: `.output/public/assets/index-axYmt3tb.css` (0.55 kB). SSR environment: `node_modules/.nitro/vite/services/ssr/assets/router-axYmt3tb.css` (0.55 kB). No warnings. |
| `bun run check` | exit 0 (`tsc --noEmit`, TypeScript 7.0.2). Run after the build, which generates the route tree. |
| `cmp .output/public/assets/index-*.css node_modules/.nitro/vite/services/ssr/assets/router-*.css` | identical |
| `PORT=43171 bun start`, then `curl http://127.0.0.1:43171/` | HTTP 200. The head has `<link rel="stylesheet" href="/assets/index-axYmt3tb.css" data-precedence="default"/>`. |
| `bun browser-check.ts http://127.0.0.1:43171` (build) | exit 0. Table below. |
| `PORT=43172 bun run dev`, then `bun browser-check.ts http://127.0.0.1:43172` (dev) | exit 0. Table below. The probe's first page load was the first request the dev server received. |

The two `bun browser-check.ts` runs, each with the server it talks to, were made with the
command sandbox disabled, because Chromium cannot start inside it (`bootstrap_check_in
org.chromium.Chromium.MachPortRendezvousServer: Permission denied (1100)`). The install,
build, type check, `cmp` and `curl` rows ran sandboxed.

Probe output, both runs, viewport 1280x800:

| | Build, no JavaScript | Build, hydrated | Dev, no JavaScript | Dev, hydrated |
| --- | --- | --- | --- | --- |
| Status | 200 | 200 | 200 | 200 |
| `<link rel="stylesheet">` in document order | `/assets/index-axYmt3tb.css` | same | `/virtual:stylex.css`, `/@tanstack-start/styles.css?routes=__root__%2C%2F` | `/virtual:stylex.css` (sheet disabled by the runtime) |
| `<style>` elements | 0 | 0 | 0 | 2 |
| Where the `padding-top: 13px` rule is | the linked asset, `@layer priority2` | same | linked `/virtual:stylex.css`, `@layer priority2` | `<style id="__stylex_virtual__">`, `@layer priority2` |
| `color` (module: `rgb(12, 34, 56)`) | `rgb(12, 34, 56)` | same | same | same |
| `padding-top` (`13px`) | `13px` | same | same | same |
| `background-color` (`rgb(250, 240, 230)`) | `rgb(250, 240, 230)` | same | same | same |
| `margin-left` (`7px`) | `7px` | same | same | same |
| `border-top-color` (`var(--spike-accent)`, defined as `rgb(200, 100, 50)` in `global.css`) | `rgb(200, 100, 50)` | same | same | same |
| `letter-spacing` (`3px`; the reset layer says `1px`) | `3px` | same | same | same |
| Console errors and page errors | 0 | 0 | 0 | 0 |

Not measured: the `:hover` value and the `@media (min-width: 5000px)` value in a browser
(both rules are in the stylesheet), hot reloading, and a project with more than one CSS
asset.

## What is needed

**Plugin position.** `stylex.vite()` first, before `tanstackStart()`, `nitro()` and
`react()`, is the position the StyleX docs ask for ("Keep `stylex.vite()` before
framework plugins to preserve Fast Refresh",
<https://stylexjs.com/docs/api/configuration/unplugin>) and the one the fixture uses. With
it moved to the end of the list, `bun run build` still exited 0 with the rule in both CSS
outputs (same asset hash), the dev server's first response carried the same two links,
and `bun browser-check.ts` exited 0 against the build and against the dev server. So the
position does not decide whether the CSS arrives. Fast Refresh was not exercised in either
position.

**One CSS file imported by the root route.** In a build the plugin appends the StyleX
rules to an existing CSS asset. TanStack Start already links that asset from the first
response, so the build needs no link of its own.

**Dev server: link the virtual stylesheet.** Without it, the dev server's first response
linked only `/@tanstack-start/styles.css?routes=__root__%2C%2F` (the content of
`global.css`), so no StyleX rule reached the page before hydration (the check read
`color: rgb(0, 0, 0)` and `padding-top: 0px` with JavaScript disabled), while
`GET /virtual:stylex.css` returned the rules with `Content-Type: text/css`. With
JavaScript on, the dev runtime then added the rules in a `<style>` element and the same
page read the module's values, so the missing link shows only as unstyled first paint.
Adding
`links: import.meta.env.DEV ? [{ rel: 'stylesheet', href: '/virtual:stylex.css' }] : []`
to the root route's `head()` puts the link in the first response.

**Declare the layer order.** With `useCSSLayers: true` and the reset in `@layer reset`,
the build passed and the dev server failed before hydration:

```
"pass": "no-javascript"
"links": ["/virtual:stylex.css", "/@tanstack-start/styles.css?routes=__root__%2C%2F"]
"mismatches": ["letterSpacing: expected 3px, got 1px"]
```

In the build the global CSS comes first in the one asset, so `reset` is the first layer
and loses. On the dev server the StyleX sheet is linked first, so `priority1` and
`priority2` are declared before `reset`, and the reset wins until the dev runtime swaps
the link for a `<style>` at the end of the head (the hydrated pass of the same run read
`3px`). `useCSSLayers: { before: ['reset'] }` (a documented option) makes the StyleX sheet
start with the order statement, and both servers then agree. lightningcss shortens that
statement to `@layer reset;` and leaves the priority layers to their block order.

**Global rules outside a layer beat every StyleX rule.** Measured on the build with the
reset moved out of its layer (`p { letter-spacing: 1px; }` at the top level): the probe
read `letter-spacing: 1px` before and after hydration against the module's `3px`. The
StyleX docs state the same. Any carried rule that a StyleX rule must override has to go
into a layer named in `before`.

**Client and server outputs.** The client environment and the SSR environment each emit
a CSS asset with the StyleX rules appended, byte-identical here. Only the client's is
copied to `.output/public`; `.output/server` holds no CSS. The asset is named
`index-<hash>.css` on the client and `router-<hash>.css` in the SSR environment. The
plugin's default target is a file named `index.css` or `style.css`, else the first CSS
asset; with one CSS file that is unambiguous. A template with several CSS assets should
set `cssInjectionTarget`.

**lightningcss targets.** The plugin runs lightningcss over the collected rules with
`browserslistToTargets(browserslist())`. The fixture has no browserslist configuration, so
the defaults apply: 36 entries today, among them Chrome 109, Firefox 153, Safari 26.6 and
iOS Safari 18.5 as the oldest of each. With those targets the output is rewritten but
equivalent:

| Module | Emitted |
| --- | --- |
| `rgb(12, 34, 56)` | `#0c2238` |
| `rgb(250, 240, 230)` | `linen` |
| `@media (min-width: 5000px)` | `@media (width >= 5000px)` |

Running the same lightningcss with `browserslist('chrome 100')` kept `(min-width: 5000px)`.
The range syntax therefore depends on the targets, and the targets move with the installed
`caniuse-lite` unless the project pins them (`browserslist` in `package.json` or
`lightningcssOptions.targets`). A check that compares emitted CSS text with the module's
text will see these rewrites; computed values are unaffected.

**The appended rules are not minified.** Vite minifies `global.css`; the StyleX block is
appended afterwards as lightningcss printed it, with newlines and indentation.

**Dev markup differs from build markup.** On the dev server the element also carries a
debug class and an attribute: `class="probe__probe.box x1in2kq6 ..."` and
`data-style-src="mochi-stylex-spike:src/styles/probe.ts:5"`. Server and client render the
same thing, so hydration reported no error, but a structure comparison against a dev
server will see them.

**Type checking.** `tsc --noEmit` passes under TypeScript 7.0.2. The dynamic import of
`virtual:stylex:runtime` has no types and carries a `@ts-ignore`, as in the Vite guide.

## For the next increments

* The fixture is the seed for the TanStack Start template variant: the dependency pins,
  the `stylex.vite` options, the dev link and the runtime import are the parts to carry.
* The `before` list in `useCSSLayers` and the layer names in the global stylesheet have to
  come from one place, or the dev server and the build will disagree again.
* The route tree file is git-ignored in the fixture and generated by the build, so
  `bun run check` only passes after `bun run build`. The template solves this with
  `scripts/generate-route-tree.ts`; the fixture does not copy it.
