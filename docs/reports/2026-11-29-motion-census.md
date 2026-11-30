# Motion and graphics census, 2026-11-29 (M1)

Measured on the three local corpus captures with the code at `73af3c3` (branch
`feat/motion-survey`). This is a measurement, not an assertion: no number here is compared
with the numbers the plan breakdowns carried, and none is a test threshold. Counts and library
names only; no site text.

## Captures (pinned)

| Site | Capture (under `.mochi/trials/`, git-ignored) | `manifest.json` SHA-256 (first 16) | 1440x900 evidence, concatenated, SHA-256 (first 16) |
| --- | --- | --- | --- |
| Natural | `20261108-normalized/natural/capture` | `eaf62af64296d862` | `8ebf8539c600c911` |
| Infinite Garden | `20261108-normalized/infinitegarden/capture` | `17beebb1a58d27a7` | `3343a101512e3f59` |
| Microsoft AI | `20261108-microsoft-ai/capture-modules` | `305ecc9f9d5374dc` | `d867643e1c39e45e` |

The pins, run in each capture directory: `shasum -a 256 manifest.json` and
`cat reconstruction/pages/*-1440x900.json | shasum -a 256` (the shell's sorted glob order).

Each site was assembled twice with the release build:
`mochi semantic <capture> --out <new dir> --assemble --captured-css`. The new inventory keys of
`project.report.json` (`surfaces`, `libraries`, `script_motion`, `techniques`,
`custom_elements_defined`, `css_animated_elements`, `css_transition_elements`, with
`custom_elements` and `graphics`), sorted with `jq -S`, are byte-equal between the two runs
for all three sites (SHA-256 prefixes `21331fcdd2435c82`, `3c068b1f68643be9`,
`50769a6e5b8c9742`). Route counts are for the 1440x900 viewport, the assembler's default.
The selection is `jq -S '[.inventory[] | {route, surfaces, libraries, script_motion,
techniques, custom_elements_defined, css_animated_elements, css_transition_elements,
custom_elements, graphics}]'`. After the review fixes (code at `b6cf4b1`), the debug builds of
`5875874` and `b6cf4b1` give byte-equal `project.report.json` files on all three captures,
with the same three prefixes. After the second review (code at `6336a49`), two debug runs
are byte-equal per site; against the `42fb3f1` debug build the only change on the corpus is
the `found_by` text of Garden's 4 presumed canvases (selection prefix `d79cc6bf54233e36` for
Garden; Natural and Microsoft AI unchanged), and every other output file is equal.

## Libraries: three levels per site (decision D24)

Level 1 bundled: the library's own code is in a chunk the route loads. Level 2 call site: a
call into it is in a loaded chunk. Level 3 rendered: the captured route shows its output. Only
level 3 counts as "uses". A library absent from a row has no signature on that route; GSAP,
ScrollTrigger and Paper Shaders have none on any route.

| Site | Route | Library | Level | Version | Rendered evidence |
| --- | --- | --- | --- | --- | --- |
| Natural | `/` | three | 3 rendered | r183 | 1 canvas with three's `data-engine` attribute |
| Natural | `/` | r3f | 3 rendered | not in a literal | that canvas is drawn from the chunk that bundles r3f |
| Natural | `/` | motion | 2 call site | not in a literal | none |
| Natural | `/` | orbit-controls, pcss-soft-shadows | 1 bundled (in the scene chunk) | not in a literal | none |
| Natural | `/pay`, `/request` | three, r3f, orbit-controls, pcss-soft-shadows | 1 bundled (scene chunk loaded, no canvas) | three r183 | none |
| Natural | `/pay`, `/request` | motion | 2 call site | | none |
| Garden | `/` | lenis | 3 rendered | 1.3.11 | `html` carries the `lenis` class; carried vendored per D07(e) |
| Garden | `/articles`, article page | (none) | | | |
| Microsoft AI | all 3 routes | jquery | 2 call site | 3.7.1 | none (0 rendered) |
| Microsoft AI | model page | d3 | 1 bundled | not in a literal | none; see the gaps below |

### Unverified call sites (level 2 on a captured route)

Each one is reachable through code the capture loaded, and nothing on the route shows that it
ran. D24 counts them as named entries (also for H1).

| Site | Library | Call site (chunk @ byte offset) | Routes |
| --- | --- | --- | --- |
| Natural | motion | entry chunk @ 2503633 | 3/3 |
| Natural | motion | entry chunk @ 2504395 | 3/3 |
| Natural | motion | entry chunk @ 2504746 | 3/3 |
| Microsoft AI | jquery | header plugin chunk @ 264, the `(function ($) { .. })(jQuery)` form (D24 amendment) | 3/3 |

Chunks are named by role; `libraries[].call_sites` in each route's inventory gives the path.

Natural: 3 entries. Garden: 0. Microsoft AI: 1.

## Surfaces (canvas and video)

| Site | Route | Element | Creating chunk, found by | Library on the element | Context kinds the creating chunk requests |
| --- | --- | --- | --- | --- | --- |
| Natural | `/` | 1 canvas | the scene chunk, by three's `data-engine` | three r183 (chunk also bundles r3f, orbit-controls, pcss-soft-shadows) | 2d, webgl2 |
| Garden | `/` | 5 canvases | 1 by a `jsx("canvas")` call with its classes; 4 presumed (`found_by` "presumed: ..."): no rule names them, and the chunk is the only loaded same-host one requesting a context | none | 2d |
| Microsoft AI | `/` | 1 canvas | the GL block chunk, which defines the enclosing custom element | none (site-owned) | 2d, webgl, webgl2 (with the chunk it imports) |
| Microsoft AI | model page | 1 canvas | the chart module, named by its enclosing custom element's URL attribute | none | 2d |
| Microsoft AI | model page | 1 video | not drawn by script; not counted as a canvas | | |

No canvas is left "not found" on the corpus, but Garden's 4 presumed canvases are not
attributed: the survey sees only the same-host chunks the capture saved (`load_js` drops other
hosts), so a canvas drawn by a script from another host would be presumed the same way. The
other 4 canvases are named by a rule (an attribute, an enclosing element or a call site). The
context column lists every literal kind the
chunk requests, which can be more than the element uses (Natural's scene chunk also requests
2d contexts for helper canvases).

## Techniques and script motion, per route

Script motion counts are recorded only inside a function chain. Kinds: `animate` (Web
Animations `.animate()` with keyframes), `in_view_observer` (`new IntersectionObserver` with a
callback), `inline_style_write` (`x.style.p =`, `x.style[k] =`, `setProperty`,
`Object.assign(x.style, ..)`), `frame_loop` (`requestAnimationFrame(f)` inside `f`). The
numbers count call sites in the loaded chunks, library code included (Natural's `animate`
count includes Motion's own driver in the entry chunk), not elements.

| Site | Route | animate | in-view observer | inline style write | frame loop | canvas contexts (2d / webgl / webgl2) | GLSL ES 3 strings | custom elements defined | CSS-animated elements | CSS-transition elements |
| --- | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: | ---: | ---: |
| Natural | `/` | 34 | 3 | 267 | 7 | 12 / 0 / 1 | 1 | 0 named (1 call) | 14 | 102 |
| Natural | `/pay` | 34 | 2 | 265 | 6 | 12 / 0 / 1 | 1 | 0 named (1 call) | 13 | 53 |
| Natural | `/request` | 34 | 2 | 265 | 6 | 12 / 0 / 1 | 1 | 0 named (1 call) | 13 | 53 |
| Garden | `/` | 13 | 6 | 189 | 7 | 3 / 0 / 0 | 0 | 0 | 174 | 50 |
| Garden | `/articles` | 5 | 2 | 18 | 1 | 0 / 0 / 0 | 0 | 0 | 0 | 9 |
| Garden | article page | 4 | 1 | 12 | 0 | 0 / 0 / 0 | 0 | 0 | 0 | 0 |
| Microsoft AI | `/` | 0 | 22 | 346 | 7 | 4 / 2 / 1 | 11 | 51 | 0 | 70 |
| Microsoft AI | `/models` | 0 | 22 | 345 | 7 | 4 / 2 / 1 | 4 | 50 | 0 | 65 |
| Microsoft AI | model page | 0 | 23 | 360 | 8 | 6 / 2 / 1 | 4 | 50 | 0 | 33 |

Microsoft AI custom elements on `/`: 51 defined by loaded chunks (50 in the theme entry chunk,
1 in the GL block chunk); of the 35 custom elements in the inventory's `custom_elements` list,
12 are defined by a loaded chunk and 23 are not (on all three routes 23 are not; D24
amendment: the external header host's chunks are loaded but absent from the capture).

CSS in the captured stylesheets: a text count over the CSSOM rule texts of each 1440x900
evidence page (no sheet in these pages falls back to `text_source`), not a fingerprint in the
survey (see the gaps). The commands, per evidence page `p` in route order:

- `@keyframes` blocks: `jq -r '.stylesheets[].rules[]' p | grep -o '@keyframes' | wc -l`
- `animation-timeline` occurrences: `jq -r '.stylesheets[].rules[]' p | grep -oE
  'animation-timeline: ?[^;})]*[;})]' | sort | uniq -c`

| Site | `@keyframes` blocks per route | `animation-timeline` occurrences per route, other than `auto` |
| --- | --- | --- |
| Natural | 70 / 65 / 65 | 4 on each route: 1 declaration naming a custom timeline; 2 empty longhands (`animation-timeline: ;`, in 2 rules whose other `animation-*` longhands are empty too, apart from a `var()`-based `animation-delay`; consistent with CSSOM serializing a shorthand set through `var()`); 1 `@supports (animation-timeline: scroll())` condition, not a declaration. So 1 valued declaration per route; `scroll()` is never a declared value |
| Garden | 3 / 1 / 1 | 0 |
| Microsoft AI | 30 / 30 / 30 | 0 |

`animation-timeline: auto` occurs 4 / 1 / 1 times on Natural's routes and 0 elsewhere.

## Source path per behaviour (decision D07)

Measured with `mochi export <capture> --out <new dir> --compatibility` (debug build) on each
capture; `route_modes` in `.mochi/export.json`.

| Site | Behaviour | Source path |
| --- | --- | --- |
| Natural | three/r3f scene and entry-chunk motion, 3 routes | esm (`vite_esm_binding_recovery`), 3/3 routes |
| Natural | CSS keyframes and the named animation timeline | CSS, carried as CSS (not a script path) |
| Garden | scroll controller, Lenis, 5 canvases on `/` | turbopack (`static_turbopack_to_editable_esm`), 1/1 |
| Garden | motion on `/articles` and the article page | refused: "conflicting client module 948684" (both routes) |
| Microsoft AI | custom-element controllers, GL hero, charts, 3 routes | native (`native_custom_elements_esm`), 3/3 routes |

Route recovery: 7 of 9 (Natural 3, Garden 1, Microsoft AI 3), now measured rather than carried.

## Slicer precheck per corpus root (D07 hedge)

The D07 option-0 scripts 02, 03 and 09 (local, under `.mochi/handoff/`, not committed because
they read third-party chunks) were run with Node on the recovered roots of the exports above.

| Root | Effect share | JSX-bearing references (names) | Component-scope inputs |
| --- | --- | --- | --- |
| Garden `/` (the Turbopack root) | 1 effect, 86,375 B of the 88,324 B component (97.8%); controller closure 173,175 of 174,791 B of the root (99.08%) | 9 (4): 5 site view-module references (2 names), 4 JSX-emitting module declarations (2 names) | 3 |
| Natural `/`, `/pay`, `/request` page roots and the shared layout | no effect body over 10,000 B (largest components 5,364 / 2,008 / 2,024 / 5,253 B; effect bodies 0 to 4 B, references to functions defined elsewhere) | not applicable (script 09 needs an effect over 10,000 B) | not applicable |
| Microsoft AI, 3 routes | not applicable: the native path has no React root to slice | not applicable | not applicable |

Garden's numbers equal the ones D07 recorded (9 references, 4 names, 3 inputs, 99.1%).

## Measured gaps

- **The runtime state of CSS animations and transitions is not captured.** What the capture
  does hold: the `@keyframes` blocks and the `animation-*`/`transition-*` declarations in the
  captured stylesheet text (counted above), and each node's computed `animation-*` and
  `transition-*` longhands (the CSS-animated and CSS-transition columns read them). What it
  does not: `animation_states`, the per-element values that `getAnimations()` reports, is
  written for script-created animations only, because `src/source_capture.js:141` skips every
  animation with `animationName` or `transitionProperty`. So no capture says where a running
  CSS animation or transition stood at capture time. Of the 18 evidence pages of the three
  captures, only Garden's `/` (both viewports) has `animation_states`, with 3 nodes each
  (script animations: opacity and transform). C1 must recapture before a per-element state
  exists for the rest. For C1 and the M track; not changed here.
- **CSS `@keyframes` and `animation-timeline` are not fingerprinted by the survey.** The
  counts above are the text counts given with their commands. The route inventory reads the
  DOM and the script facts only: the captured stylesheets do not reach `inventory::route`
  (they are read by the tokens pipeline), and the IR keeps no computed `animation-timeline`
  (it is not among `ir::build::STYLE_KEYS`, although the capture records it). A fingerprint
  needs one of those two inputs, outside this increment's files.
- **A census count cannot be opened per element or call.** `script_motion` keeps kind, chunk
  and count only: `EffectRecord` carries a line and no byte offset, and a minified chunk is
  one line. Bundled-level signatures keep their offsets in the js facts, but the inventory's
  `bundled_in` lists chunks only. Only level-2 call sites reach the report as `chunk@offset`.
- **Motion at level 2 is not settled by the capture.** 3 Motion call sites on 3/3 Natural
  routes; nothing on a captured route shows them ran (no rendered trace exists before C1).
- **d3 call sites are not followed.** The model page's d3 chunk is loaded through a dynamic
  `import()` and handed to the chart renderer as a value; the AST pattern does not follow that,
  so d3 stays at level 1.
- **Frame loops through class methods are not counted** (`this.raf = requestAnimationFrame(() =>
  this.animate())` in Microsoft AI's theme chunk); only `requestAnimationFrame(f)` inside `f`.
- **Versions** for Motion, r3f, d3 and the vendored helpers are not in a literal the rules read.
- **Lenis call site** (`new Lenis(..)`) has no pattern; Garden reaches level 3 from the DOM.
- **GSAP and Paper Shaders**: signatures come from the published packages (gsap 3.15.1
  `gsap-core.js:1330` and `ScrollTrigger.js:2029`; @paper-design/shaders 0.0.82
  `dist/shader-mount.js:82`, from registry.npmjs.org) and are tested on synthetic snippets
  only: 0 corpus instances.

## Fixture pages

`tests/fixtures/site/motion/` (each technique once) and `tests/fixtures/site/decoy/` (signature
text that must give 0 hits) were captured with Chromium (`mochi serve tests/fixtures/site`,
then `mochi clone http://127.0.0.1:<port>/motion/ --max-pages 2 --source-evidence
--source-viewports 1440x900`) and assembled: `/motion` has 2 canvases from `motion/motion.js`
(2d, webgl2), 1 of each script motion kind except 2 inline style writes, 1 custom element
defined and rendered, 2 CSS-animated and 2 CSS-transition elements; `/decoy` has 0 surfaces,
libraries, techniques and script motion. Not part of the automated suite: the existing
fixture-site browser test crawls from `/` and these pages are not linked from it.

Timings on this shared machine are noisy and not reported.
