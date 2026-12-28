# Semantic conversion: IR, Base UI patterns, emitters

`mochi semantic` turns **one captured page** into a report of every Base UI
pattern it can prove, and with `--emit` into typed TSX that uses direct Base UI
primitives only under `src/components/ui/`. It does not change `mochi export`.

```sh
mochi semantic .mochi/evidence/trials/<run>/natural/capture --out /new/dir --emit
#   report.json  report.md  project/src/{components,components/ui,data,types}/
```

`--page N` picks a manifest page, `--viewport 1440x900` the evidence file
(default: the widest), `--no-js` ignores the original bundles. The output
directory must not exist. Emitted files are a project **fragment**, not a
runnable app: merge them into an exported project (`@/` alias, React 19,
`@base-ui/react` 1.9.0).

## Pipeline (all deterministic, AST/IR based; no regex or string patching)

| Stage | Module | Evidence |
| --- | --- | --- |
| IR | `semantic::ir` | captured DOM + computed style; effective role (HTML-AAM table), accessible name (labelledby > label > native > content > title), ARIA state, inert/hidden. Node ids are capture node indices. |
| Operated controls | `semantic::patterns::recorded` | What each control did when the capture opened it ([operate.md](operate.md)): the menu it added, the panel it showed, the texts it changed. Those nodes are numbered on from the page's own and are part of the same tree, so every later stage reads a menu like the rest of the page. |
| Script facts | `semantic::js` | oxc AST of the page's own bundles (`capture.resources`, same host): `useState` pairs, `jsx(..)` call sites with static props, class tokens (state-dependent ones separated), handlers resolved through symbol tables (toggle, set key, toggle key), `.map` loops with static item lists, `Escape` listeners, `matchMedia` listeners with their guard, scroll-lock assignments, `useEffect` dependency effects. React Compiler memo-cache reads are not treated as definitions. |
| Linking | `semantic::patterns::Links` | DOM element ↔ JSX site by shared class tokens, literal props, literal text; component call sites kept apart from the intrinsic element inside; wrappers without classes inherit the parent site of linked children. Ties are *ambiguous* and link nothing. |
| Recognition | `semantic::patterns` | `RULES` table: candidate selector + required / supporting / contra (veto) checks with weights. Confidence = 0.5 + 0.5·(supporting − contra)/Σsupporting once all required checks pass. First accepting rule claims an element. |
| Repeats | `semantic::components` | Merkle hash (tag, role, non-state classes, attribute names, child hashes; text/values ignored) → instances; lock-step walk gives text/attribute/class-variant slots; Zhang–Shasha tree edit distance reports near duplicates. Names come from `data-component`, BEM classes (utility classes are rejected), link/button labels, headings, an ancestor `data-component`; otherwise the group is reported, **not** extracted. |
| Emit | `semantic::emit` | `ui/<primitive>.tsx` wrappers, compositions, data modules, repeated-component files, `types/custom-elements.d.ts`. |

## Rule table (what maps to what)

| Rule | Base UI | Main evidence |
| --- | --- | --- |
| `recorded.menu`, `recorded.select`, `recorded.combobox`, `recorded.dialog`, `recorded.alert-dialog`, `recorded.popover`, `recorded.tooltip`, `recorded.navigation-menu`, `recorded.menubar` | the primitive of that name | The control was seen to add it. The role of what it added decides; without one, whether it covers the window (dialog), came with the pointer and holds nothing to click (tooltip), or floats over the page (popover). Several that open with the pointer in one navigation are one `NavigationMenu`. These go before every other rule. |
| `dialog.element` | none | The browser's own `<dialog>`. It stays one: its buttons get `command="show-modal"` or `close` and `commandfor`, which need no script. |
| `dialog.role`, `alert-dialog.role` | `Dialog` / `AlertDialog` | role, `aria-modal`, fixed layering, inert while closed, bundle state. Trigger from `aria-controls`/`aria-owns` or from the handler that toggles the bundle's open state. Escape, scroll lock, focus trap are *provided*; media-query/route resets stay app code. |
| `tabs.tablist` | `Tabs` | tablist + tabs, `aria-controls` panels, one selected. Link tabs render as `<a>`. |
| `toggle-group.pressed`, `toggle.pressed` | `ToggleGroup` / `Toggle` | sibling `aria-pressed` buttons. |
| `accordion.disclosure-group`, `collapsible.disclosure` | `Accordion` / `Collapsible` | `aria-expanded` + panel (`aria-controls`, labelledby, adjacent sibling); single/multiple and "open item cannot be closed" from the handler (`SetKey` vs `ToggleKey`). |
| `navigation-menu.hover-state` | `NavigationMenu` | pointer-enter handlers that set one state to distinct keys. |
| `navigation-menu.popup-links` | `NavigationMenu` | `aria-haspopup` triggers inside a navigation landmark whose popups are mostly links (recognized; **not emitted yet**). |
| `popover.haspopup`, `menu.role`, `menubar.role`, `tooltip.role` | `Popover`, `Menu`, `Menubar`, `Tooltip` | roles and `aria-haspopup`, with what the page holds for them. Written when the page has what they open; a tooltip only when it was seen. |
| `switch.role`, `checkbox.role`, `radio-group.*` | `Switch`, `Checkbox`, `RadioGroup` | roles / native inputs. A native input stays native. |
| `combobox.editable`, `select.combobox` | `Combobox`, `Select` | editable vs non-editable combobox. A native `<select>` stays native. |
| `field.native`, `button.native` | `Field`, `Button` | a text field with its label; a button that was seen to do something where it stands, such as copy a command. Every other button stays plain markup. |

Every interactive element no rule accepts is listed under *Unrecognized* with
the reason and the rules that nearly matched.

A component is named after `data-component`, a class of its root that is no utility, its
accessible name, or the `id` of the one panel it opens. Where that gives nothing, or a name whose
file another control has, a short heading above it is the name (`Themes` → `ThemesTabs`), then
what its first members say (`Go`, `Rust` → `GoRustTabs`). A control without any of these is
reported and stays plain markup.

One component stands for several controls only when their markup is the same but for the ids that
tie their parts together and, with translated styles, when they look the same: two plans whose
"Monthly / Yearly" switches show other prices are two components. When no name is left, controls
that differ only in what they were set to share one, and the report says how they differ.

## Measured (page 0, 1440×900, initial state)

| Site | Controls | Bound to a primitive | Notes |
| --- | ---: | --- | --- |
| Natural | 102 (19 buttons, 83 links) | all 19 buttons: Dialog 1, Tabs 7 (2 lists), ToggleGroup 4, Accordion 3, NavigationMenu 3, Button 1 | the compat export used one primitive (Button) |
| Infinite Garden | 31 | Accordion 3, Button 18 | this page has 3 `aria-expanded` triggers; other pages were not analyzed |
| Microsoft AI | 251 | Tabs 5, Switch 2, Combobox 2, NavigationMenu 4, Accordion 2, Collapsible 1, Button 6 | no JSX bundle: DOM/ARIA evidence only |

These are counts of recognized controls, not fidelity claims. The emitted
fragments for the three pages pass `tsc --strict` against `@base-ui/react`
1.9.0; none has been rendered or compared with the original (parity belongs to
`mochi check-parity`).

## Checking the emitted TSX

The fragments are type-checked outside the test suite (needs an installed export for
`node_modules`): copy the emitted `src/` beside a `node_modules` containing
`typescript`, `react`, `@types/react` and `@base-ui/react@1.9.0`, add a `tsconfig.json`
(`strict`, `jsx: react-jsx`, `moduleResolution: Bundler`, `paths: {"@/*": ["./src/*"]}`)
and run `tsc --noEmit`. The three example pages pass. This proves the output type-checks
against the Base UI typings, not that it behaves like the original.

## Assembling a whole project

```sh
mochi semantic <capture> --out /new/dir --assemble [--viewport 1440x900] [--routes N] [--no-tokens | --captured-css]
cd /new/dir/project && bun install --frozen-lockfile && bun run check && bun run build
bun run dev                                  # http://127.0.0.1:3000 (PORT=... overrides)
```

`--assemble` writes a complete TanStack Start project (`mochi semantic` without it writes
the fragment described above). It reuses the compat exporter's `package.json`, `bun.lock`,
`vite.config.ts`, `tsconfig.json` and route-tree script read-only, so the two generators share
one stack and `--frozen-lockfile` stays valid. Nothing under `src/export*` is touched.

| Part | How it is made |
| --- | --- |
| Routes | one file route per captured path (`/` is `index`, `/blog/x` is `blog.x`); a captured path that is a prefix of another captured path is written `models_.x` so it does not become that route's layout and both pages render; query/fragment variants, other origins, paths that cannot be file routes and name collisions are skipped with the reason; a trailing slash is dropped and said so |
| Root document | `src/routes/__root.tsx`: `HeadContent`, `Outlet`, `Scripts`, `<html>`/`<body>` attributes from the leaf route's loader |
| Head | title, `meta`, canonical from the capture; icon links and JSON-LD from the mirrored HTML response with the same whitelist as `export::head` (mirrored, since that module is private to the exporter); a per-response `csp-nonce` meta is dropped |
| Markup rules | whitespace collapses only on ASCII whitespace (or not at all, where the page's `white-space` keeps spaces or line breaks), literal `&amp;` text is escaped, `srcset` follows the HTML tokenization, `src`/`srcset`/`poster`/`use href` are mapped to the copied files, captured form values become `defaultValue`/`defaultChecked`; not emitted at all (and counted per reason): scripts, styles, framework runtime elements (`next-route-announcer`), elements with a `javascript:` URL, iframe content documents; neighbouring text nodes are one text; the text of a `<textarea>` is its `defaultValue`; attributes React cannot type on the element go through a `Record<string, string>` spread, in React's spelling; inline event handlers (`onclick="…"`) are not emitted; `style` attributes are dropped and counted; captured state-like classes stay on plain markup and are dropped only on parts of compositions |
| Page | `src/pages/<route>.tsx`: the captured `<body>` as TSX, a list of named components (*How the source is laid out* below); compositions that take page props (the dialog's `pathname`, hover-nav `dropdowns`) get their hooks and props there; a controlled tab set keeps its state in its composition and starts at the captured tab |
| Components | what one page shows in `src/components/<route>/…`, what several show in `src/components/shared/…`, drawings in `src/components/icons/…`, data in `src/data/<route>/…` or `src/data/shared/…`, wrappers in `src/components/ui/` |
| Assets, fonts | files referenced by `src`/`srcset`/`poster` and by `url()` in the stylesheets (found with the CSS tokenizer) are copied byte for byte from the capture's `site/` to `public/<same path>`; an answer to a query string is named after the picture and size it was asked for (`/_image?href=/docs.webp&w=900` is `/docs-900w.webp`), and a file from another host is below `/external/<host>/`; references follow, in markup, styles and class names, and a `srcset` size the capture has no file for is left out; `.mochi/provenance/assets.json` lists source, size, SHA-256 and referrers, and what was not copied |
| Styles | default: the `tokens` workstream's translation of each route's computed author styles (`translate`, per captured page) into Tailwind utilities, applied through `emit::StyleBridge` (`StylePlan::bridge()`). The bridge is asked for **every** emitted element, class-less ones and `<html>`/`<body>` (via `element_props`) included; `js-*` hook classes stay beside the translated classes. One central `src/styles/tokens.css`, the carried `@keyframes`/`@font-face`/`@property` rules (`at-rules.css`, one copy of each) and the few looks that no utility can say (`recipes.css`, plain CSS) are imported by `src/styles/app.css` (Tailwind theme and utilities, no preflight). Recipe names are unique across routes (`StyleOptions::reserved_names`); per-route reports and class maps are under `.mochi/provenance/styles/`. `--captured-css` keeps the captured class names and imports the tokenized captured stylesheets instead (also the fallback, with a gap, when the translation fails). Static equality checks only; `url()` in an arbitrary-value class is copied as an asset |
| Structure | the Base UI parts keep the captured element where it differs from the part's default tag, with the attributes only that element takes (`render={<a href="/plan" />}`, `<li />`, `<section />` …), and say so to Base UI (`nativeButton={false}`); an `id` stays where a link or a label of the page refers to it, `aria-labelledby` where it names something outside the control; the link of an accordion or toggle that only operates it loses its address; tabs that hold more than text or have attributes of their own are written out one by one; a bare link in a navigation list is a `NavigationMenu.Link` without an `Item` wrapper |

### How the source is laid out

The emitters write each page on its own, in one file and the files of its controls. Then
`semantic::project::outline` reads all of it as syntax trees and lays it out for a reader:

1. **What pages share is written once.** Components that several pages show become one file in
   `src/components/shared/`: the header, the menus, the footer. Where they differ only in which
   link is the current page, the component works that out from the address (`useIsCurrent`), so the
   pages hand it nothing. A look that only plain CSS can say has one name on every page that has it.
2. **Blocks that repeat are components with props.** Blocks of the same build become one component;
   what they say differently are its props. Two components that are 80% alike are one too, as long
   as that takes at most three props for classes, two for content and twelve in all. Three or more
   have to save lines, a pair at least twelve, or they stay as they are.
3. **Pages are lists of sections, and no file is longer than 300 lines.** A page's sections become
   components, and what is still too long is split again at its largest parts. State and handlers
   stay with their component and are handed down.

4. **What two components both say is written once.** A footer that is laid out differently on the
   home page stays a component of its own, but its links, pictures and texts stand in one file that
   both read, such as `src/data/shared/footer-content.ts`: `<a className={…}
   {...footerContent.joinUs} />`. That takes two components that say at least 60% the same, and three
   things or more; any other that says three of these reads them there too, such as the header. How
   each looks is written in each.

Names come from the capture where it has any (`data-component`, a class such as `.site-footer`),
else from the heading, the label or the text. They are a guess where a page gives little to go by:
a card without a heading can be called `HomeCard2`.

Not done: controls of one page that differ only in a text, such as the sections of a sidebar, stay
one component each (`GuidesButton`, `HelpersButton`), and a header whose layout differs between
pages is written for each layout.

**The proof.** Every component made here is put back in its place, props filled in, and the result
is compared element by element with what the emitters wrote. Every file is also read back after it
is written. When either differs, the project keeps the files as the emitters wrote them, and the
report says so under `layout`. That proves that the markup is the same, not that it is well named.

`project.report.json` has the outcome under `layout`: what is shared, how often each component is
used, which files are still over 300 lines. `MOCHI_NO_OUTLINE=1` leaves the step out, to compare a
project with and without it.

### Controls that change their look

A snapshot shows every control in one state. For the controls that become components, the project
also holds the other one, so a tab shows its panel and a question its answer. How that looks is
taken from what the capture saw when it operated the control ([operate.md](operate.md)). What nobody
saw is worked out:

1. `patterns::linked` finds content that no ARIA ties to its buttons. Tabs without a `tabpanel`
   and rows of `aria-pressed` buttons are matched with a group of like siblings nearby, one per
   button in the same order, all hidden but the one at the selected button's place. The match
   report says that position is the only tie.
2. `semantic::switches` lists each control that is placed in the project, member by member: which
   element becomes which part and which attribute Base UI sets there (`data-open` on an accordion
   item, `data-panel-open` on its trigger, `data-active` on a tab, `data-hidden` on its panel,
   `data-popup-open` on what opens a menu).
3. The style translation resolves every element of a control in both states and writes the
   difference behind that attribute ([tokens.md](tokens.md), *Controls*).
4. The emitters leave out the captured state (`data-state`, `aria-hidden`, `--open`). A panel or
   popup that keeps its box while closed is not hidden by Base UI (`hidden={false}`), or it could
   not animate open; it stays `inert` where the original was, or where the original hid it from
   screen readers. Its closed classes take it out of sight instead: the author's, or, where no rule
   of the page does it, those the style translation adds and reports (`closed_by_assumption`). One
   with `hidden="until-found"` is `hiddenUntilFound`.

`--captured-css` keeps the captured class names and with them the captured state.

### What a control opens and changes

What a script adds when a control is operated is written with the parts of Base UI, from the markup
it had then:

- **Its place in the page** is the one it had, so the styles that reached it there still do:
  `Portal` gets the element of that place as its `container`. Something that lies over the page and
  stands at its end, such as a dialog, goes where Base UI puts it by itself.
- **Its place on the screen** follows from the styles of the original where these say it. Where a
  script had measured it, Base UI measures, with the side, the alignment and the distance that were
  recorded.
- **What else changes** is written by the component that holds the state, each thing as a condition
  on it: `{copied ? 'Copied!' : 'Copy'}`, an element that comes or goes, an attribute. The component
  then stands for the smallest part of the page around all of it. What is more than 150 elements
  away, or belongs to another component, is left out and listed as a gap.
- **What looks different elsewhere** while something is open or chosen gets classes for it, such as
  `group-has-data-popup-open/page:overflow-hidden`. They name the control
  (`group-has-[:where(.search-dialog)[data-popup-open]]/page:`) where another one like it does
  something else.
- **Several controls** that do the same share one component. Those that do not get one each. A
  button elsewhere on the page that opens the same dialog is tied to it by a handle
  (`createHandle()`).
- **A control right inside another**, such as tabs that are themselves the panel of a question, is
  written inside it. The element they share belongs to the outer one.
- **A tip and a click** on one button are both written. The buttons of a form keep their `name` and
  value, so the form sends what it did.
- **A control that a script writes once more** when it is first used, as search fields that load
  late do, is the one that was there: what appears beside it is what it opens. A custom property
  that the script sets around the place at that moment is written on what appears. One that holds
  the height of the window (`--vh`) is written in units of the window, so it is right on every
  screen. The shapes of a drawing with a `<style>` of its own say their colours themselves.
- **A sidebar that a narrow page slides in** and a wide one always shows stays a part of the page.
  The button holds the state, the cover behind the sidebar and the Escape key close it, and it is
  no dialog. Where the wide page does not show it either, it is one.
- **What the browser does by itself** it goes on doing: `<details>`, `popover` with `popovertarget`,
  native inputs, and `<dialog>`, whose buttons say `command="show-modal"` and `commandfor`
  ([supported by the current browsers](https://developer.mozilla.org/en-us/docs/web/api/invoker_commands_api)).

What a choice in a list or a menu leads to was not recorded, so it is left to `onValueChange` and
`onClick`; the component says which option is chosen and nothing more.

`scripts/semantic/verify-project.sh <project> / /pay ...` runs the three commands and then
server-renders each route.

Verified for the three example captures (this commit): `bun install --frozen-lockfile`,
`bun run check` and `bun run build` pass, and every route server-renders with status 200 and its
captured title, and no two routes render the same visible text (called through the built handler, no port opened; `scripts/semantic/ssr-check.mjs`). Hydration and rendering in a
browser were **not** checked here.

### What scrolling a page moves and draws

`mochi clone --source-evidence` and `mochi operate` record what scrolling a page does
([operate.md](operate.md#what-scrolling-a-page-does)). The project says it as named motions, and the
elements say which ones they have:

```tsx
<h2 className="text-4xl" data-motion="rise">Seeds</h2>
```

```ts
// src/motion/home.ts
export const motions: Motions = {
  rise: {
    from: { opacity: 0, translate: '0px 16px' },
    steps: [[-0.8, { opacity: 1, translate: '0px 0px' }]],
    duration: 300,
  },
  'fade-out': {
    scene: 'page',
    from: { opacity: 1 },
    to: { opacity: 0 },
    scrub: [[100, 0], [400, 1]],
  },
}
```

- `steps` are taken when the page gets to a place, and taken back on the way up unless the motion is
  `once`. `scrub` follows the scrolling: how much of the way `to` a look is done at which place.
- A place is a share of the window: 0 when the top of the element reaches the top of the window, -1
  when it is still a window below. It is measured from the element, or from a `scene` around it: the
  nearest element with that `data-scene`. With `scene: 'page'` it is the pixels that are scrolled,
  with `scene: 'whole-page'` the share of the page, as for a bar that shows how much was read.
  An element that is moved or scaled at rest is measured from where it stands without that.
  Scenes are chosen so that one place fits every captured size. Where none does, the place is one
  for each width: `{ 0: -0.8, 760: -0.7 }`.
- `back` says where a step is taken back, when that is elsewhere; `back: 'up'` wherever somebody
  scrolls up, as for a header that hides on the way down.
- What appears at a place and fades with the scrolling later on has a motion for each, as in
  `data-motion="rise fade-out"`. The one that follows says `goesOn: true`: before its first place the
  look is up to the steps of the other.
- A place is seen to 50 pixels, as the page is looked at every 50 pixels. Where several elements do
  the same and one height of the window fits all of them, that is the place, and it is better known.
- `data-motion-delay` is a delay of an element's own, for things that come one after the other. In a
  list whose items only differ in their places, such as a table of contents, each item says them
  with `data-motion-at`.
- Motions that agree have one definition, on whichever page: `src/motion/shared.ts` holds the ones
  of several pages. Their names say what they do (`rise`, `fade-in`, `draw`, `grow`).
- `src/lib/motion.ts` plays them with the Web Animations API. The look of a step is a rule by the
  strength of the classes, so what hovering or a control changes still shows. With `holds` it stays
  an animation, above all rules, because it does on the original. At the end of the page every step
  is taken: in a higher window than the captured ones some places cannot be reached. For visitors
  who ask for less motion every step is taken at once.

A canvas has `data-drawing`, and `src/lib/drawing.ts` draws it from `public/drawings/`: a JSON file
of shapes for each captured size, with frames at places of the page and the shapes on their way
between two of them, or a picture where the original draws what shapes cannot say.

A drawing (`<svg>`) that goes on moving has `data-moving`, and `src/lib/moving.ts` plays it once the
page is where it began to move on the original, over and over, while it is in sight. What its shapes
do is in `public/drawings/` too, for each captured size. It stands still for visitors who ask for
less motion, at a size where it stood still, and where nobody found out how it repeats; the report
says the last.

The markup is that of one captured size, the widest. Where a script draws the lines of an `<svg>` for
the size of the window, `src/data/<page>-shapes.json` holds what is different at the others, by
drawing (`data-shapes`), width and shape (`path 3` is the third one), and `src/lib/shapes.ts` writes
it. An element that the page does not have at another size is hidden there. One that only another
size has is missing, except for the `<source>` of a picture.

What is in a closed tab or `<details>` was never scrolled to. If it is hidden at rest and others of
its class appear when they come into sight, it does so as well.

Elements are told apart between the sizes by their tag, classes, `id`, address and text. One with
other classes at another size is the same if it says the same or has most classes in common. Where
that is not clear it is shown rather than hidden.

Limits: a rule for hovering that asks for a class only a script adds, such as `.card.in:hover`, is
not translated. A container of the page with its own scrollbar has no motions. Easing is `ease-out`
everywhere, because only the beginning and the end of a change are recorded. A canvas that moves by itself shows one moment, and so do elements other than the shapes of
a drawing that a script moves without scrolling. A WebGL scene is a picture. Between two
captured widths a page moves as at the smaller one, up to the breakpoint next to the middle.

### Inventory the IR could not map (per route, widest viewport)

| Site / route | Body elements | In components | Plain markup | Controls (primitive / links / unrecognized) | Landmarks left plain | Graphics, embeds |
| --- | ---: | ---: | ---: | --- | --- | --- |
| Natural `/` | 995 | 354 | 641 | 102 (19 / 83 / 0) | main, 2 nav, 10 section, 6 article | canvas 1, iframe 1, svg 73 |
| Natural `/pay`, `/request` | 310 each | 169 | 141 | 79 (7 / 72 / 0) | main, 2 nav, 5 section | iframe 1, picture 1, svg 10 |
| Garden `/` | 1205 | 308 | 897 | 31 (21 / 10 / 0) | header, footer, main, 2 nav, 5 of 8 sections, 24 of 30 articles | canvas 5, picture 3, svg 51 |
| Garden `/articles` | 92 | 0 | 92 | 15 (3 / 12 / 0) | all | svg 5 |
| Garden `/articles/…` | 99 | 9 | 90 | 15 (0 / 15 / 0) | most | picture 1 |
| Microsoft `/` | 1379 | 156 | 1223 | 251 (22 / 229 / 0) | all 13 nav, 6 article, 2 header, 2 footer, 5 section | canvas 1, iframe 1, svg 36 |
| Microsoft `/models` | 897 | 156 | 741 | 246 (20 / 226 / 0) | all | iframe 1, svg 24 |
| Microsoft `/models/mai-cyber-1-1-flash` | 984 | 156 | 828 | 218 (21 / 197 / 0) | all | canvas 1, iframe 1, svg 28, video 1 |

These counts are from before pages were laid out in components; a project's own report has its
counts today. "In components" means rendered by a Base UI composition or a repeated-structure component,
not that it is converted: the rest is a structural copy with the captured class names. Links
are counted separately because Base UI has no link primitive; they are between 32 % (Garden
home, 10 of 31) and 100 % (Garden article, 15 of 15) of the controls on these pages. No route was skipped. Assets not copied: Garden 17 (served from
`cdn.sanity.io`), Microsoft 3 (`uhf.microsoft.com`), Natural 0; they stay hotlinked.

### Handing the project to the parity pipeline

```sh
# offline, works now
bun benchmarks/src/parity/cli.ts inventory <capture> --out inv.json      # routes x viewports x states, gaps
mochi fingerprint-project /new/dir/project                                # prints the project hash the gate records
# needs local ports / a visible browser
mochi serve <capture> --port 8100 &
(cd /new/dir/project && PORT=3101 bun .output/server/index.mjs) &         # or bun run dev (port 3000)
bun benchmarks/src/parity/cli.ts run --inventory inv.json --reference http://127.0.0.1:8100 \
  --candidate http://127.0.0.1:3101 --out .mochi/generated/parity-runs/<new> --profile core --project /new/dir/project
```

Expect the first comparison to differ: styles are statically checked only, and what moves by itself on a
canvas shows one moment.

### Offline structure comparison

```sh
(cd project && bun run build && bun ../../scripts/semantic/ssr-check.mjs --save ../ssr / /pay)
mochi semantic <capture> --out /new/report --structure-diff /new/ssr    # structure.json, structure.md
```

Aligns the captured `<body>` with the server-rendered one (children by tag and own text,
recursively) and sorts every unmatched element: not emitted by design (script, style, link,
framework runtime elements), a dialog popup (Base UI mounts it in a portal on the client),
hidden in the capture, moved (same tag and text under another parent: a wrapper Base UI needs),
added by a Base UI part, or no counterpart. It reads no geometry, so it separates "the
element is not there" from "the parity matcher could not pair it"; it does not replace the
browser run. Server HTML only: portal content is absent from it by construction.

Snapshot at this commit (translated projects, server HTML against the evidence DOM at the widest
viewport; recompute with the commands above, no test pins these numbers): Garden is
element-for-element equal except the framework's announcer (2 captured elements) and the 6
scripts the server adds. Natural `/pay`: 310 captured, 182 rendered, 163 matched; 134 of the
unmatched are the mobile-nav dialog (a client portal, absent from server HTML by construction),
7 + 7 are elements under a Base UI wrapper. Microsoft AI: 1331 of 1379 matched on `/`, 894 of 897
on `/models`, 959 of 984 on the model page; the unmatched are mostly `<p>` elements that hold
`<div>`s (valid in the script-built DOM, restructured by the HTML parser; counted as a gap per
route) and hidden or svg elements. Pairing in the browser harness depends on geometry, which this
comparison does not read.

## Findings from the browser parity run of 7917885 (what was fixed, found, deferred)

Source: `docs/reports/2026-11-10-parity-semantic-final-outputs.md`. Causes below were found by reading the captures and the
original bundles, not by a browser run; the effect of each fix on the parity counts is not measured here.

| # | Finding | Status |
| --- | --- | --- |
| 1 | Natural desktop nav stacked: `NavigationMenu.Root` carried the captured element's classes (`display:flex`) and its `List` wrapper was a plain block between it and the items. | **Fixed.** When one captured element holds the items, `List` keeps it (tag, classes and the attributes the composition carries, box) and `Root` renders a `div` with `contents`, so the items' flex/grid parent is the captured one. Same for tabs whose root is the list (`TabsRoot` gets `contents`). |
| 2 | Menu panel: the original keeps the mobile-nav sheet in the DOM, `inert`, as a child of `<body>`; the build mounted a portal with `hidden`. | **Fixed as far as Base UI allows.** The dialog popup is `keepMounted` with `hidden={false}` and `inert={!open}`, so it is present, inert, and not display-hidden at rest. Unavoidable: `Dialog.Portal` wraps it in one `div` under `<body>` (`body>div#_R_…>popup` instead of `body>div.mobile-nav-sheet`) and the portal is absent from server HTML. Candidate named equivalence for the parity pipeline: *portal wrapper div*. The open look comes from the style translation (*Controls that change their look*, below); with `--captured-css` it does not. |
| 3 | Garden diagram parts collapse onto one point. | **Fixed (cause: repeated-structure grouping).** The positions were already in the translated classes (`[left:246px]`, the bridge reads inline declarations into the cascade); the collapse came from `edge-network__slot`/`__card` instances being grouped into one component rendered from its first instance. A group whose corresponding elements differ in translated classes or inline style is no longer extracted (listed under `skipped_groups`), so each instance keeps its own. Under `--captured-css` (no translation) inline `style` attributes are emitted as a typed object instead (positions, sizes, custom properties); animation-state declarations (`transform`, `opacity`, `visibility`, `clip-path`, `filter`, `transition*`, `animation*`, stroke dash/opacity, vendor-prefixed forms) are left out there and counted per property in the route gap. The script that sets them is the `edge-network` code in chunk `e3cc149f…js` (`classList.add`, `dataset`). |
| 4 | Garden small-viewport typography (620 of 633 at 375). | **Cause found for part of it, deferred.** The bundle chooses the layout with `matchMedia("(max-width: 1023px)")` (the diagram code adds `home-engines--compact` or `--wide`; the categories component passes `layout: …?"compact":"wide"`), and `.home-engines--compact … { font-size: 10.384px }` and similar rules explain the 10.384, 11 and 10 px groups; about 120 items (12 → 16, 13 → 16) are not attributed. So the DOM differs per viewport (script-set classes), which the style translation cannot see from one snapshot. Needs the responsive milestone: per-viewport DOM variants for nodes whose classes or inline styles differ between the evidence viewports, selected by a media-query hook whose threshold is read from the bundle, with the tokens bridge asked once per viewport (coordinate with the tokens session). |
| 5 | Whitespace between inline spans lost. | **Fixed.** A whitespace-only text node between two inline neighbours (captured `display`, tag list otherwise; looking outward through an inline parent; not in flex/grid/table-structure/svg/list parents) is emitted as `{' '}`, and the leading/trailing space of a single-text element (`<span> is</span>`) is no longer collapsed away. |
| 6 | Microsoft AI React error #418 on `/` and the model page. | **Cause found and fixed at the generator.** Those two routes contain `<p>` elements holding `<div>`s (inside `split-text`); script-built DOM allows it, the HTML parser closes the `<p>`, so the server HTML differs from the client tree (`/models` has none). Such a `<p>` (when rendered as plain markup; not counting content inside a `button` or svg) is now emitted as `<div role="paragraph">` and counted as a gap; author selectors on `p` do not match it under `--captured-css`. Not verified in a browser. |
| 7 | Garden canvases blank. | **Plan only** (below). |
| 8 | Garden `Updated 11/8/2026`. | **Cause found, deferred.** Computed at runtime by the original: `Updated ${new Date().toLocaleDateString("en-US",{month:"numeric",day:"numeric",year:"numeric"})}`; the footer's year is a separate JSX child `new Date().getFullYear()`. The capture holds the capture-day text. Emitting a runtime date needs the JS-fact link from a text node to a call-site child expression that contains a `Date` call (client-only, `suppressHydrationWarning`); not built. |

## Known gaps (kept explicit in the report)

- The DOM of one viewport. Without recorded states ([operate.md](operate.md)) the other state of a
  control is worked out from the stylesheets (*Controls that change their look*), and content that
  a script adds on use is absent.
- Only React/JSX bundles yield script facts; hand-written DOM scripts do not.
- Tabs without `tabpanel` keep panel content outside the component unless it is found by position.
- Without recorded states, the menus of a navigation that a script renders on hovering are absent.
- Without recorded states, trigger icons that a script swaps with the state are not recovered;
  icons that the page's CSS swaps are. How long the pointer has to rest on a button before
  something opens is not measured: the project says a tenth of a second.
- Links inside a nested accordion that close the dialog get an `onNavigate` prop; close handlers
  with no linked element, or inside repeated-structure components, are listed as gaps.
- Accordion without a heading emits no `Accordion.Header`; the runtime behavior
  of that arrangement is not exercised.
- A control that is recognized but not placed as a component keeps the state the capture showed;
  so does everything under `--captured-css` (a tabs gap says when the selected tab's styles differ).
- Base UI needs a `Root` element around a `List` (Tabs, NavigationMenu): where the capture
  has one element for both, the render has one extra wrapper `div` that generates no box (`contents`).
- A root-relative asset reference in an emitted file with no file under `public/` is counted as
  not copied and listed (`refs::dangling`, independent of what the resolver was asked).
- Utility-class detection for naming is a prefix/digit heuristic.
- `popup-links` navigation is recognized but has no composition emitter yet. A menu, a list or a
  dialog that the page does not hold, and that was not opened during the capture, stays plain
  markup. So does one that the page shows all the time although its button says it is closed.

## Later milestones and file boundaries (disjoint file sets)

| Milestone | New files only | Reads |
| --- | --- | --- |
| Animations that run by themselves on a canvas or in WebGL, as owned drawing code | `src/semantic/graphics/**` | `canvas` nodes, `surfaces`, `semantic::js` facts, `lift` manifests |
| Reconstructed assets | `src/semantic/assets/**` | capture `site/` and `resources` |
| Styles bridge | `impl StyleBridge` in `src/semantic/tokens/bridge.rs` | `semantic::tokens::TokenSet` |
| A layout route for the shared header and footer (each page places the shared components itself today) | `src/semantic/layout/**` | `src/components/shared/` as `project::outline` writes it |
| Responsive variants (one evidence viewport per route today) | `src/semantic/responsive/**` | `Doc` per viewport from `evidence::load` |
