# Semantic report

- page: `reconstruction/pages/1-0.json`
- url: https://example.test/models/
- viewport: Some((200, 200))
- controls: 25 (23 bound to a Base UI primitive, 22 of them not `Button`; 1 native links; 1 unrecognized)
- by primitive: {Accordion: 3, Button: 1, Checkbox: 1, Combobox: 3, Field: 2, Menu: 3, RadioGroup: 2, Select: 3, Switch: 2, ToggleGroup: 2, Tooltip: 1}
- scripts: 2 bundle files loaded, 0 ambiguous DOM<->script links, parse failures: [], skipped: [("app.js", "listed as a resource but not present under site/")]
- repeated groups: 1 (0 extractable with semantic names); emitted components: 3; patterns skipped: 10

## Recognized patterns

Plain `Button` matches (1; Base UI Button via `components/ui/button.tsx`, nodes): 54

### [0] Combobox — `combobox.editable` (confidence 1.00)

root: node 23 `<input>` “Search” 
state: Uncontrolled { default: None, observed_from: "empty input in the capture" }

parts: {"Input": 1, "Item": 1, "List": 1, "Root": 1}
- evidence (Aria, +0.00) combobox.editable: role combobox — effective role `combobox` (Some(Explicit))
- evidence (Dom, +0.00) combobox.editable: editable — editable <input>
- evidence (Aria, +0.40) combobox.editable: controls a listbox — controls node 25 with role listbox
- evidence (Aria, +0.20) combobox.editable: aria-expanded — aria-expanded present
- evidence (Aria, +0.20) combobox.editable: accessible name — accessible name `Search` (Some(AriaLabel))
- GAP: option source (static list vs async suggestions) is not observable in the capture

### [1] Select — `select.combobox` (confidence 0.75)

root: node 29 `<select>` “Country” 
state: Uncontrolled { default: None, observed_from: "selected option in the capture" }

parts: {"Item": 2, "Root": 1, "Trigger": 1}
- evidence (Dom, +0.30) select.combobox: native select — element <select>
- evidence (Aria, +0.20) select.combobox: accessible name — accessible name `Country` (Some(AriaLabel))

### [2] Menu — `menu.role` (confidence 0.83)

root: node 38 `<div>` “Actions” 
state: Uncontrolled { default: Some("closed"), observed_from: "capture" }

parts: {"Item": 2, "Popup": 1, "Root": 1, "Trigger": 1}
- evidence (Aria, +0.00) menu.role: role menu — effective role `menu` (Some(Explicit))
- evidence (Structure, +0.00) menu.role: owns menu items — 2 member(s)
- evidence (Aria, +0.20) menu.role: accessible name — accessible name `Actions` (Some(AriaLabel))

### [3] Switch — `switch.role` (confidence 1.00)

root: node 11 `<input>` “Dark mode” 
props: {"defaultChecked": "false"}
state: Uncontrolled { default: Some("false"), observed_from: "aria-checked/checked in the capture" }

parts: {"Root": 1}
- evidence (Aria, +0.00) switch.role: role switch — effective role `switch` (Some(Explicit))
- evidence (Aria, +0.30) switch.role: aria-checked — aria-checked present
- evidence (Aria, +0.30) switch.role: accessible name — accessible name `Dark mode` (Some(AriaLabel))
- evidence (Dom, +0.20) switch.role: native checkbox input — native <input type="checkbox">
- GAP: a native <input> stays as it is: the browser draws and operates it

### [4] Switch — `switch.role` (confidence 0.88)

root: node 59 `<button>` “Notify me” (.notify)
props: {"defaultChecked": "true"}
state: Uncontrolled { default: Some("true"), observed_from: "aria-checked/checked in the capture" }

parts: {"Root": 1, "Thumb": 1}
- evidence (Aria, +0.00) switch.role: role switch — effective role `switch` (Some(Explicit))
- evidence (Aria, +0.30) switch.role: aria-checked — aria-checked present
- evidence (Aria, +0.30) switch.role: accessible name — accessible name `Notify me` (Some(AriaLabel))

### [5] Checkbox — `checkbox.role` (confidence 1.00)

root: node 15 `<input>` “Agree” 
props: {"defaultChecked": "false"}
state: Uncontrolled { default: Some("false"), observed_from: "aria-checked/checked in the capture" }

parts: {"Root": 1}
- evidence (Aria, +0.00) checkbox.role: role checkbox — effective role `checkbox` (Some(Implicit))
- evidence (Aria, +0.40) checkbox.role: accessible name — accessible name `Agree` (Some(NativeLabel))
- evidence (Dom, +0.30) checkbox.role: native checkbox input — native <input type="checkbox">
- GAP: a native <input> stays as it is: the browser draws and operates it

### [6] RadioGroup — `radio-group.role` (confidence 1.00)

root: node 17 `<div>` “Plan” 
props: {"defaultValue": "item-1"}
state: Uncontrolled { default: None, observed_from: "checked radio in the capture" }

parts: {"": 1, "Radio": 2}
- evidence (Aria, +0.00) radio-group.role: role radiogroup — effective role `radiogroup` (Some(Explicit))
- evidence (Structure, +0.00) radio-group.role: owns radios — 2 member(s)
- evidence (Aria, +0.30) radio-group.role: one selected — exactly one member selected in the capture
- evidence (Aria, +0.30) radio-group.role: accessible name — accessible name `Plan` (Some(AriaLabel))

### [7] Tooltip — `tooltip.role` (confidence 0.50)

root: node 46 `<div>` “More” 
state: Static

parts: {"Popup": 1, "Root": 1, "Trigger": 1}
- evidence (Aria, +0.00) tooltip.role: role tooltip — effective role `tooltip` (Some(Explicit))

### [8] ToggleGroup — `toggle-group.pressed` (confidence 0.88)

root: node 5 `<div>` “View” 
props: {"defaultValue": "[\"grid\"]", "multiple": "false"}
state: Uncontrolled { default: Some("grid"), observed_from: "aria-pressed in the capture" }

parts: {"": 1, "Toggle": 2}
- evidence (Structure, +0.00) toggle-group.pressed: at least two pressed-state buttons — 2 member(s)
- evidence (Aria, +0.30) toggle-group.pressed: exactly one pressed — exactly one member selected in the capture
- evidence (Structure, +0.30) toggle-group.pressed: same-shaped buttons — members share one structural hash
- GAP: ToggleGroup keeps the original aria-pressed semantics; when the buttons switch which content is visible, Tabs would be the more accurate role, but the DOM does not say so

### [9] Accordion — `accordion.disclosure-group` (confidence 1.00)

root: node 63 `<ul>` (.faq)
props: {"defaultValue": "[\"one\"]", "keepMounted": "true", "multiple": "false"}
state: Controlled { state: "o", initial: Some("0"), observed: Some("one"), moved_by_others: [] }

parts: {"Item": 3, "Panel": 3, "Root": 1, "Trigger": 3}
- evidence (Structure, +0.00) accordion.disclosure-group: two or more disclosures — 3 member(s)
- evidence (Structure, +0.00) accordion.disclosure-group: every trigger has a panel — panels resolved via aria-controls, aria-controls, aria-controls
- evidence (Aria, +0.30) accordion.disclosure-group: panels wired by aria-controls — panels referenced through aria-controls/aria-labelledby
- evidence (Style, +0.20) accordion.disclosure-group: collapsed panels are inert/hidden — collapsed panels are inert/hidden in the capture
- evidence (Structure, +0.30) accordion.disclosure-group: same-shaped items — members share one structural hash
- evidence (Js, +0.20) accordion.disclosure-group: state recovered from the bundle — site `button` (line 1) in accordion-index.js has bound state or handlers
- evidence (Dom, +0.00) disclosure.keep-mounted — collapsed panels are present in the captured DOM

recovered from `accordion-index.js`:
- state `o` = useState(0) at line 1
- provided by the primitive: aria-expanded / aria-controls wiring; Enter/Space activation, arrow-key navigation (Accordion)
- stays application code: none
- GAP: the original never closes the open item by activating it again; Base UI Accordion allows it, so onValueChange must ignore an empty value (app code)

### [10] Field — `field.native` (confidence 1.00)

root: node 51 `<input>` “Name” 
state: Static

parts: {"Control": 1, "Root": 1}
- evidence (Dom, +0.00) field.native: native form control — native <input>
- evidence (Aria, +0.50) field.native: accessible name — accessible name `Name` (Some(AriaLabel))

### [11] Field — `field.native` (confidence 1.00)

root: node 52 `<textarea>` “Bio” 
state: Static

parts: {"Control": 1, "Root": 1}
- evidence (Dom, +0.00) field.native: native form control — native <textarea>
- evidence (Aria, +0.50) field.native: accessible name — accessible name `Bio` (Some(AriaLabel))

## Unrecognized controls (1)

- node 49 `<div>` role=Some("slider") name=Some("Volume"): no rule accepted role `slider`

## Repeated structures

- 3× subtree of 4 elements, first node 64: name **unresolved** (no source), 3 slot(s), NOT extracted — no semantic component name: no shared data-component, class block, or named ancestor; 1 varying slot(s) have no derivable semantic prop name; the group is not extracted

Near-duplicate sibling pairs (small tree edit distance, not extracted): 0

## Emitted

- `src/components/models/notify-switch.tsx` ← match 4 (Switch), no data module; name from root class `notify`
- `src/components/models/view-toggle-group.tsx` ← match 8 (ToggleGroup), no data module; name from accessible name `View`
  - GAP: ToggleGroup keeps the original aria-pressed semantics; when the buttons switch which content is visible, Tabs would be the more accurate role, but the DOM does not say so
  - GAP: the state used by the original to switch the visible content is not part of this component; bind it through value/onValueChange
- `src/components/models/faq-accordion.tsx` ← match 9 (Accordion), no data module; name from root class `faq`
  - GAP: the original never closes the open item by activating it again; Base UI Accordion allows it, so onValueChange must ignore an empty value (app code)
  - GAP: the original has no heading around its triggers: Accordion.Header is omitted; runtime behavior of Accordion.Trigger without a Header is not exercised here

## Skipped

- match 3 (Switch): a native checkbox works without a component and stays one
- match 0 (Combobox): no composition emitter for this primitive yet (recognized and reported; no ui wrapper or component is generated)
- match 1 (Select): no composition emitter for this primitive yet (recognized and reported; no ui wrapper or component is generated)
- match 2 (Menu): no composition emitter for this primitive yet (recognized and reported; no ui wrapper or component is generated)
- match 5 (Checkbox): no composition emitter for this primitive yet (recognized and reported; no ui wrapper or component is generated)
- match 6 (RadioGroup): no composition emitter for this primitive yet (recognized and reported; no ui wrapper or component is generated)
- match 7 (Tooltip): no composition emitter for this primitive yet (recognized and reported; no ui wrapper or component is generated)
- match 10 (Field): no composition emitter for this primitive yet (recognized and reported; no ui wrapper or component is generated)
- match 11 (Field): no composition emitter for this primitive yet (recognized and reported; no ui wrapper or component is generated)
- match 12 (Button): no composition emitter for this primitive yet (recognized and reported; no ui wrapper or component is generated)

Dropped while rendering content: 0 inline style attributes, state classes {}.

## Limits

- Evidence is the initial captured state of one page and viewport: states the capture never entered (open menus, other tabs) are known only from the recovered scripts, and only where they were recovered.
- Script facts come from original React/JSX bundles; sites built without JSX call sites (hand-written DOM scripts) yield DOM/ARIA evidence only.
- Links from DOM elements to script sites use shared class tokens, literal props and rendered text; ties are reported as ambiguous and link nothing.
- Confidence is a rule score, not a probability. No emitted output has been compared to the original in a browser; parity belongs to the parity pipeline.
- Original class names are kept on emitted elements until the styles workstream supplies Tailwind classes; state-modifier classes are dropped and listed.
