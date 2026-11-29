# Oracle step failures on the three corpus sites (2026-11-29)

D27 counts every scheduled oracle state with a step error against the surface (`F_k` in
`J = |C∩G| / |C∪G∪F|`). In the recorded `*-sem-final-core-1` runs most one-click states
failed, so `J_1` was bottom on all three sites whatever the surface said. This report classifies
every failure by cause, says which ones were oracle or inventory bugs and how they were fixed,
and gives oracle step success before and after. It holds counts and cause classes only; no
site content.

## Setup

- Oracle: the pinned headless shell (playwright-core 1.65.1, `chromium_headless_shell-1255`,
  Chromium 159.0.8154.6, `env.pinned: true`) through `benchmarks/src/parity/driver.ts`
  `runState`, reference side only, on `mochi serve <capture>` for each corpus capture.
  Third-party hosts are blocked, as in every parity run.
- The recorded runs also used a local reference (`reference: http://127.0.0.1:8000` in their
  `run.json`, with third-party hosts in each state's `blocked` list), not a live site. No live
  site was measured here: the descriptors come from the capture, and a live page may have
  changed since then.
- States: the `core` profile (`selectStates`). Depth 0 is every core state with no steps
  (document loads). Depth 1 is every core interaction state: menu, tab and popup clicks, hovers,
  and the 12-press Tab sequence. kappa(states) is the share of states with no step error.
  kappa(steps) is the share of steps without an error. A toggle-twice state whose two clicks
  fail counts as two failed steps.
- "Before" is the code at `cad859b` with its inventories, which are byte-identical in states to
  the recorded inventories. "After" is this branch with inventories regenerated from the same
  captures.
- The machine was shared with other agents. Load averages ranged from 27 to 217 during the
  runs, so every timing here is noisy.

## Diagnosis (code at cad859b)

For each failing state, the target step was replayed with the full Playwright call log, the
in-page probe (`find`, a shadow-piercing search, `elementFromPoint` at the click point, the
computed style of the target and its ancestors) and the capture's own evidence for the node
(`reconstruction/pages/*.json`: attributes, bounds, resolved styles). `describe()` and `find()`
agreed for every element that was found (`find(describe(e)) === e` in all probes).

| Site | Pointer states | Failing | Cause class (count of failing states) |
|---|---|---|---|
| Natural | 34 | 24 | **A. inert**: the target sits in a closed drawer, an `inert` ancestor in the capture and at run time; Playwright retries `element is inert` (24) |
| Microsoft AI | 42 | 39 | **B. absent**: rendered by a blocked third-party script, whose custom elements never upgrade, so no element of any tag carries the name. In the capture it also has no box (24). **C. no box**: inside a closed menu (`display:none` ancestor; zero-size box; `element is not visible`) (6). **D. hidden in the first viewport**: inside a closed hover menu (`pointer-events:none`, opacity-0 ancestor); the pointer lands on page content behind it (`<x> intercepts pointer events`) (6). **E. off page**: a skip link at negative x, hovered; `element is outside of the viewport` (3) |
| Garden | 20 | 1 recorded; 7 at load average 100-217 | **F. scroll-revealed late**: `visibility:hidden` and `pointer-events:none` in the capture, 8,000+ px down the page. A scroll-driven story reveals it 1.1 to 18.4 s after `scrollIntoViewIfNeeded`, depending on CPU load, against a 5 s action timeout (`element is not visible`) |

Garden reveal latency, measured from scroll to Playwright-visible: 10 trials gave 1.1 to 3.7 s.
30 trials gave 2.3 to 7.5 s, 19 of them over 5 s. 6 trials at load average about 140 gave 7.1 to
18.4 s. The target became visible in every one of the 46 trials. Scrolling with the wheel instead
of jumping took 10 to 26 s to reveal it (8 trials), so it is not a cure.

Latent oracle bugs found while building the property tests, with no corpus failure behind them.
`describe()` gave controls inside an open shadow root `nth: -1`, so `find(describe(e))` was
null. `aria-labelledby` ids were looked up in the document instead of the control's own tree.

## Fixes

| Class | Fix | Where |
|---|---|---|
| A, C, E | The inventory derives no one-step state for a control the capture shows inert, without a box (`display:none` on it or an ancestor) or at negative page coordinates. Each one is listed in a `needs-prior-step` gap per route and viewport. No scroll or wait can make such a control actionable; only another step can. | `inventory.ts` `reach()` |
| B | Not fixable in a closed-world oracle: the control does not exist without the blocked script. Its capture evidence has no box (class C), so the inventory no longer schedules it. | (inventory, as C) |
| D | Not fixed. The capture shows the control hidden inside the first viewport, which is the same evidence as a control whose entrance reveal had not finished, so no static rule tells them apart safely. The step error now names the class (`[<x> intercepts pointer events]`). | named only |
| F | A pointer step whose target the capture shows hidden below the first viewport carries `timeoutMs: REVEAL_TIMEOUT_MS` (20,000 ms; the largest latency measured was 18.4 s at load average about 140). The action stays `ElementHandle.click()`/`hover()`; only that step's timeout changes. | `inventory.ts`, `driver.ts` `runStep` |
| shadow DOM | `find`/`describe` candidates are the document's elements in tree order, then those of open shadow roots, so light-DOM `nth` is unchanged. Labels resolve in the element's own tree. | `collect.js` |
| all | A failed step names the last actionability check in Playwright's call log, so step errors can be classified from summaries. | `driver.ts` `withActionability` |

No step changed meaning. Every step is still a Playwright pointer action on the element the
state names: no JS `el.click()`, no keyboard substitute, no other element. The synthetic-page
tests assert `event.isTrusted` on the clicked element and assert refusals (inert, covered) stay
refusals. The check names come from playwright-core 1.65.1 `lib/coreBundle.js`, in the
`_retryAction` loop of ElementHandle (`element is not visible`, `element is outside of the
viewport`, `<x> intercepts pointer events`, `element is inert`, `element is not <state>`). See
also https://playwright.dev/docs/actionability.

## Oracle step success, before and after (mochi serve, pinned shell)

| Site | kappa_0 before | kappa_0 after | kappa_1 states before | kappa_1 states after | kappa_1 steps before | kappa_1 steps after |
|---|---|---|---|---|---|---|
| Natural | 18/18 | 18/18 | 16/40 (0.40) | 16/16 (1.00) | 22/52 (0.42) | 16/16 (1.00) |
| Microsoft AI | 18/18 | 18/18 | 9/48 (0.19) | 24/42 (0.57) | 15/60 (0.25) | 33/54 (0.61) |
| Garden | 21/21 | 21/21 | 19/26 (0.73) | 26/26 (1.00) | 27/34 (0.79) | 34/34 (1.00) |

The schedule changed, so the denominators differ.
- Natural: the 24 class-A states left the core run. All 24 had failed in the recorded run and in
  the before run.
- Microsoft AI: 33 states left the core run (24 B, 6 C, 3 E). All 33 had failed in both. The core
  cap then admitted 27 states that were skipped before. 15 of them pass. 12 fail with class D
  (closed mobile menu items).
- Microsoft AI after: 18 failures, all class D: 6 carried over and 12 newly admitted.
- Garden: same 26 states. 18 states (8 of them in core) gained `timeoutMs`. The 7 class-F
  failures pass. A second run of the old code just before the after runs, at load average 32
  to 43, failed 6 of the same states with class F (kappa_1 20/26). So the fix is not explained by
  a quieter machine.

Formerly passing states, before against after:
- D27's alpha abstraction (A2: role, name, expanded, selected, checked, open, hidden of every
  interactive element) is equal for 34/34 on Natural, 27/27 on Microsoft AI and 39/40 on Garden.
- The one Garden difference is `home.desktop1440.keyboard.tab12`, the state the D27 challenge
  already found alpha-nondeterministic across independent runs.
- Focus order is equal for 34/34, 27/27 and 40/40. The reached scroll position is equal for
  34/34, 25/27 and 39/40.
- `diffRuns(before, after)` over those states gives identical, different and unsettled counts of
  20, 5, 9 on Natural, 9, 13, 5 on Microsoft AI and 13, 25, 2 on Garden. Two runs of the old code
  (`before` against `before2`) give 22, 3, 9, then 12, 12, 3, then 14, 26, 0. That is the
  site-level nondeterminism of two page loads. On the D27 abstraction, the old pair agrees
  34/34, 27/27 and 40/40, and the old/new pair 34/34, 27/27 and 39/40.

## Fixtures

- Parity example: every scheduled step of every state passes, reference and candidate, for the
  equivalent-markup candidate and all ten variants. That gives kappa_1 = 1 over its four
  interaction states (`menu.open`, `menu.escape`, `hover.docs`, `keyboard.tab4`). Asserted in
  `parity-browser.test.ts`.
- Synthetic pages, one per cause class: shadow-root control, three same-named controls (nth 2),
  delayed reveal with `timeoutMs`. All three are clicked, with trusted events, so kappa_1 = 3/3.
- The negative controls are refused with their named check: inert, covered, and the delayed
  reveal with the 5 s default.
- `find(describe(e)) === e` holds for every element of the synthetic pages and the two parity
  fixture pages in Chromium. It holds for every element of 150 generated DOMs in happy-dom, with
  duplicate names, labels and nested open shadow roots, and `find` never returned an element
  that `describe` calls differently.
- Two mutated `find()` bodies are caught by those properties: one falls back to the first match,
  one ignores shadow roots.
- The agent fixture shops (`origin/feat/agent-fixtures`) were not run: they are not on this
  branch and have no inventory.

## What remains

- Microsoft AI kappa_1 < 1 because of class D (18 states). Scoring those controls needs depth-2
  states (open the menu, then click), or a capture taken after the page reached rest that can
  rule out an unfinished entrance reveal.
- Class B is a capture gap. The closed-world copy does not contain the third-party header at all.
