# Semantic project report

- capture: `<capture>`
- viewport: widest captured viewport per route
- routes: 3 assembled, 0 skipped
- files: 54
- framework: tanstack-start; start: `bun run start`; rendered HTML: `.output/server/_ssr/ssr.mjs`
- assets: 2 copied (31 bytes), 6 not copied
- styles: none — no stylesheet is included: the pages render unstyled
- ui primitives: ["Accordion", "Collapsible", "Combobox", "Dialog", "Menu", "NavigationMenu", "RadioGroup", "Switch", "Tabs", "Toggle", "ToggleGroup"]
- verify with: bun install --frozen-lockfile && bun run check && bun run build

## Routes

### `/` (HomePage)

- evidence: `reconstruction/pages/0-0.json`
- body elements 21: 20 inside components, 1 plain markup
- controls 7: by primitive {Dialog: 1, NavigationMenu: 2, Tabs: 3}, 1 native links, 0 unrecognized
- patterns recognized {Dialog: 1, NavigationMenu: 1, Tabs: 1}; not placed: []
- repeated structures 0, near-duplicate pairs 0; components made for blocks and sections 0
- landmarks (total/in components): header 1/0, nav 1/1
- graphics/embeds {}; forms {"button": 3}; scripts omitted 0; custom elements []
- components: 3 compositions, 0 files for blocks and sections

### `/models` (ModelsPage)

- evidence: `reconstruction/pages/1-0.json`
- body elements 42: 28 inside components, 14 plain markup
- controls 25: by primitive {Accordion: 3, Button: 1, Checkbox: 1, Combobox: 3, Field: 2, Menu: 3, RadioGroup: 2, Select: 3, Switch: 2, ToggleGroup: 2, Tooltip: 1}, 1 native links, 1 unrecognized
- patterns recognized {Accordion: 1, Checkbox: 1, Combobox: 1, Field: 2, Menu: 1, RadioGroup: 1, Select: 1, Switch: 2, ToggleGroup: 1, Tooltip: 1}; not placed: []
- repeated structures 1, near-duplicate pairs 0; components made for blocks and sections 1
- landmarks (total/in components): main 1/0, section 3/3
- graphics/embeds {}; forms {"button": 11, "input": 4, "select": 1, "textarea": 1}; scripts omitted 0; custom elements []
- components: 6 compositions, 1 files for blocks and sections

### `/models/x` (ModelsXPage)

- evidence: `reconstruction/pages/2-0.json`
- body elements 35: 24 inside components, 11 plain markup
- controls 5: by primitive {Collapsible: 1, Toggle: 1}, 3 native links, 0 unrecognized
- patterns recognized {Collapsible: 1, Toggle: 1}; not placed: []
- repeated structures 1, near-duplicate pairs 0; components made for blocks and sections 3
- landmarks (total/in components): main 1/0, section 1/0
- graphics/embeds {"svg": 1}; forms {"button": 2}; scripts omitted 0; custom elements ["core-tabs"]
- components: 2 compositions, 3 files for blocks and sections


## Gaps

- /: 4 link target(s) are same-origin paths that were not captured and answer 404 in this project: /a, /b, /c, /pricing
- /models: 6 recognized pattern(s) render as plain markup (the per-route report says why)
- /models: 1 link target(s) are same-origin paths that were not captured and answer 404 in this project: /x
- /models/x: 1 <p> element(s) contain block-level elements in the capture (built by script, which allows it); HTML cannot hold that (the parser closes the <p>, hydration fails), so each one rendered as plain markup is emitted as a `div` with role="paragraph" (author selectors on `p` no longer match it under --captured-css)
- /models/x: 2 element(s) carry an inline `style` attribute in the capture (set by script as the captured state of the page): 1 emit it as a typed style object (positions, sizes, custom properties); animation-state declarations are left out because nothing runs the script that moves them on: {"opacity": 2, "transform": 1}
- /models/x: 3 link target(s) are same-origin paths that were not captured and answer 404 in this project: /ana, /bo, /cy
- styles: --no-tokens given; the project has no stylesheet
- assets: 3 root-relative asset reference(s) in the emitted files have no file under public/ (they answer 404): /ana.png, /bo.png, /cy.png
- assets: 6 referenced asset(s) were not copied (other hosts, missing from the mirror); see .mochi/provenance/assets.json
- behavior: no original script runs. Controls that were recognized are Base UI compositions that start as the capture shows them; the capture operated none of them, so what a script adds on use is absent (`mochi operate` records it). Every other interactive behavior (forms, analytics) is absent
- motion: the pages were not scrolled when they were captured, so what that shows and moves is absent (`mochi operate` records it); what moves by itself, or on an entrance, is only there as far as the styles say it
- graphics: a canvas shows the shapes it was seen to draw while the page was scrolled; one that moves by itself shows a moment of it, and one that shapes cannot say (WebGL, pictures, gradients) a picture of a moment
- responsive: each route renders the DOM of one evidence viewport; DOM that differs between viewports is not merged
- layout: 0 component file(s) are shared by routes, 2 component(s) stand for blocks that repeat and 2 for a part of a page; put back in their places they are the pages as they were written (144 elements compared). Their names come from the capture where it has any, else from headings and texts
- text: copy is inline in the page and component sources; no content or translation layer
