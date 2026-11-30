# Semantic report

- page: `reconstruction/pages/0-0.json`
- url: https://example.test/
- viewport: Some((200, 200))
- controls: 7 (6 bound to a Base UI primitive, 6 of them not `Button`; 1 native links; 0 unrecognized)
- by primitive: {Dialog: 1, NavigationMenu: 2, Tabs: 3}
- scripts: 3 bundle files loaded, 0 ambiguous DOM<->script links, parse failures: [], skipped: [("app.js", "listed as a resource but not present under site/")]
- repeated groups: 0 (0 extractable with semantic names); emitted components: 3; patterns skipped: 0

## Recognized patterns

Plain `Button` matches (0; Base UI Button via `components/ui/button.tsx`, nodes): 

### [0] Dialog — `dialog.role` (confidence 0.90)

root: node 6 `<div>` “Navigation” (.nav-sheet)
props: {"modal": "true"}
state: Controlled { state: "open", initial: Some("false"), observed: Some("closed"), moved_by_others: ["reset when pathname changes (e.g. route change)", "close when media query `(max-width: 900px)` stops matching"] }

parts: {"Popup": 1, "Root": 1, "Trigger": 1}
- evidence (Aria, +0.00) dialog.role: role dialog — effective role `dialog` (Some(Explicit))
- evidence (Aria, +0.30) dialog.role: aria-modal — aria-modal="true"
- evidence (Dom, +0.10) dialog.role: closed in the initial capture — inert/hidden in the captured initial state
- evidence (Js, +0.25) dialog.role: state recovered from the bundle — site `div` (line 1) in dialog-route.js has bound state or handlers
- evidence (Aria, +0.15) dialog.role: accessible name — accessible name `Navigation` (Some(AriaLabel))

recovered from `dialog-route.js`:
- state `open` = useState(false) at line 1
- line 1: effect on [pathname] sets `open` to false
- line 1: Escape listener sets `open` to false
- line 1: matchMedia `(max-width: 900px)` change sets `open` to false
- line 1: scroll lock tied to `open`
- provided by the primitive: Escape closes (keydown listener removed); body scroll lock while open (document.body.style.overflow effect); focus trap and restore; outside content inert while modal; role/aria-modal and labelled-by wiring
- stays application code: reset when pathname changes (e.g. route change); close when media query `(max-width: 900px)` stops matching
- GAP: no heading inside the dialog: Dialog.Title is not bound; the accessible name comes from aria-label
- GAP: no backdrop element in the captured DOM; Dialog.Backdrop is not emitted

### [1] Tabs — `tabs.tablist` (confidence 0.90)

root: node 11 `<div>` “Latest models” 
props: {"defaultValue": "alpha"}
state: Uncontrolled { default: Some("alpha"), observed_from: "the tab with aria-selected=true in the capture" }

parts: {"List": 1, "Panel": 3, "Root": 1, "Tab": 3}
- evidence (Aria, +0.00) tabs.tablist: role tablist — effective role `tablist` (Some(Explicit))
- evidence (Structure, +0.00) tabs.tablist: owns tabs — 3 member(s)
- evidence (Aria, +0.20) tabs.tablist: exactly one tab selected — exactly one member selected in the capture
- evidence (Aria, +0.30) tabs.tablist: tabs control panels — every member's aria-controls resolves
- evidence (Aria, +0.10) tabs.tablist: accessible name — accessible name `Latest models` (Some(AriaLabel))
- evidence (Structure, +0.20) tabs.tablist: same-shaped tabs — members share one structural hash

### [2] NavigationMenu — `navigation-menu.hover-state` (confidence 1.00)

root: node 34 `<nav>` (.links)
state: Controlled { state: "m", initial: Some("null"), observed: None, moved_by_others: [] }

parts: {"Item": 2, "List": 1, "Root": 1, "Trigger": 2}
- evidence (Structure, +0.00) navigation-menu.hover-state: two or more hover items — 2 member(s)
- evidence (Js, +0.00) navigation-menu.hover-state: state recovered from the bundle — site `div` (line 1) in nav-hover.js has bound state or handlers
- evidence (Structure, +0.30) navigation-menu.hover-state: each item holds a button or link — every item contains a button or link
- evidence (Aria, +0.30) navigation-menu.hover-state: inside a navigation landmark — inside a navigation landmark
- evidence (Structure, +0.20) navigation-menu.hover-state: same-shaped items — members share one structural hash

recovered from `nav-hover.js`:
- state `m` = useState(null) at line 1
- provided by the primitive: open/close, hover intent, focus management; arrow-key navigation
- stays application code: none
- GAP: dropdown content is rendered by script while hovered and is absent from the captured DOM; NavigationMenu.Content bodies cannot be bound
- GAP: pointer-intent timing (enter/leave delays) of the original is not recovered; Base UI uses its own delay props

## Unrecognized controls (0)


## Repeated structures


Near-duplicate sibling pairs (small tree edit distance, not extracted): 0

## Emitted

- `src/components/home/nav-sheet.tsx` ← match 0 (Dialog), no data module; name from root class `nav-sheet`
  - GAP: no heading inside the dialog: Dialog.Title is not bound; the accessible name comes from aria-label
  - GAP: no backdrop element in the captured DOM; Dialog.Backdrop is not emitted
  - GAP: the popup is mounted while closed (keepMounted, `inert`, not `hidden`) in a portal: Base UI wraps it in one extra `div` under <body> that the capture does not have; its styles are the closed-state ones baked from the capture, so the open look is not generated
  - GAP: trigger children (the icon) are emitted as captured in the closed state; whether the bundle renders different children when open is not analyzed
  - GAP: provided by Dialog and therefore not re-implemented: Escape closes (keydown listener removed); body scroll lock while open (document.body.style.overflow effect); focus trap and restore; outside content inert while modal; role/aria-modal and labelled-by wiring
- `src/components/home/latest-models-tabs.tsx` ← match 1 (Tabs), src/data/home/latest-models-tabs.ts; name from accessible name `Latest models`
- `src/components/home/links-navigation-menu.tsx` ← match 2 (NavigationMenu), no data module; name from root class `links`
  - GAP: dropdown content is rendered by script while hovered and is absent from the captured DOM; NavigationMenu.Content bodies cannot be bound
  - GAP: pointer-intent timing (enter/leave delays) of the original is not recovered; Base UI uses its own delay props

## Skipped


Dropped while rendering content: 0 inline style attributes, state classes {}.

## Limits

- Evidence is the initial captured state of one page and viewport: states the capture never entered (open menus, other tabs) are known only from the recovered scripts, and only where they were recovered.
- Script facts come from original React/JSX bundles; sites built without JSX call sites (hand-written DOM scripts) yield DOM/ARIA evidence only.
- Links from DOM elements to script sites use shared class tokens, literal props and rendered text; ties are reported as ambiguous and link nothing.
- Confidence is a rule score, not a probability. No emitted output has been compared to the original in a browser; parity belongs to the parity pipeline.
- Original class names are kept on emitted elements until the styles workstream supplies Tailwind classes; state-modifier classes are dropped and listed.
