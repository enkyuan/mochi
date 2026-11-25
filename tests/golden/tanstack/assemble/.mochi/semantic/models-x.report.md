# Semantic report

- page: `reconstruction/pages/2-0.json`
- url: https://example.test/models/x
- viewport: Some((200, 200))
- controls: 5 (2 bound to a Base UI primitive, 2 of them not `Button`; 3 native links; 0 unrecognized)
- by primitive: {Collapsible: 1, Toggle: 1}
- scripts: 1 bundle files loaded, 0 ambiguous DOM<->script links, parse failures: [], skipped: [("app.js", "listed as a resource but not present under site/")]
- repeated groups: 1 (1 extractable with semantic names); emitted components: 3; patterns skipped: 0

## Recognized patterns

Plain `Button` matches (0; Base UI Button via `components/ui/button.tsx`, nodes): 

### [0] Toggle — `toggle.pressed` (confidence 0.75)

root: node 5 `<div>` (.sound)
props: {"defaultPressed": "false"}
state: Uncontrolled { default: Some("false"), observed_from: "aria-pressed in the capture" }

parts: {"": 1}
- evidence (Structure, +0.00) toggle.pressed: single pressed-state button — 1 member(s)
- evidence (Aria, +0.30) toggle.pressed: accessible name — accessible name `Mute` (Some(AriaLabel))

### [1] Collapsible — `collapsible.disclosure` (confidence 0.89)

root: node 9 `<div>` (.plans)
props: {"defaultOpen": "false", "keepMounted": "true"}
state: Uncontrolled { default: None, observed_from: "aria-expanded in the capture" }

parts: {"Panel": 1, "Root": 1, "Trigger": 1}
- evidence (Structure, +0.00) collapsible.disclosure: one disclosure — 1 member(s)
- evidence (Structure, +0.00) collapsible.disclosure: trigger has a panel — panels resolved via aria-controls
- evidence (Aria, +0.30) collapsible.disclosure: panel wired by aria-controls — panels referenced through aria-controls/aria-labelledby
- evidence (Style, +0.20) collapsible.disclosure: collapsed panel is inert/hidden — collapsed panels are inert/hidden in the capture
- evidence (Aria, +0.20) collapsible.disclosure: accessible name — accessible name `Plans` (Some(Content))
- evidence (Dom, +0.00) disclosure.keep-mounted — collapsed panels are present in the captured DOM

## Unrecognized controls (0)


## Repeated structures

- 3× subtree of 4 elements, first node 47: name PersonCard (data-component="PersonCard"), 5 slot(s), extractable

Near-duplicate sibling pairs (small tree edit distance, not extracted): 0

## Emitted

- `src/components/models-x/person-card.tsx` ← 3 repeated instances of PersonCard; props: href, alt, src, title, description
- `src/components/models-x/sound-toggle.tsx` ← match 0 (Toggle), no data module; name from root class `sound`
- `src/components/models-x/plans-collapsible.tsx` ← match 1 (Collapsible), no data module; name from root class `plans`

## Skipped


Dropped while rendering content: 1 inline style attributes, state classes {}.

## Limits

- Evidence is the initial captured state of one page and viewport: states the capture never entered (open menus, other tabs) are known only from the recovered scripts, and only where they were recovered.
- Script facts come from original React/JSX bundles; sites built without JSX call sites (hand-written DOM scripts) yield DOM/ARIA evidence only.
- Links from DOM elements to script sites use shared class tokens, literal props and rendered text; ties are reported as ambiguous and link nothing.
- Confidence is a rule score, not a probability. No emitted output has been compared to the original in a browser; parity belongs to the parity pipeline.
- Original class names are kept on emitted elements until the styles workstream supplies Tailwind classes; state-modifier classes are dropped and listed.
