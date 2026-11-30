# Oracle step failures on the three corpus sites (2026-11-29)

D27 counts every scheduled oracle state that has a step error or is unsettled against the surface
(`F_k` in `J = |C∩G| / |C∪G∪F|`). In the recorded `*-sem-final-core-1` runs most one-click states
failed, so `J_1` was bottom on all three sites whatever the surface said. This report classifies
every failure by cause, says which ones were oracle or inventory bugs, how they were fixed and
which were only taken off the schedule, and gives oracle step success before and after. It holds
counts and cause classes only; no site content.

## Setup

- Oracle: the pinned headless shell (playwright-core 1.65.1, `chromium_headless_shell-1255`,
  Chromium 159.0.8154.6, `env.pinned: true`) through `benchmarks/src/parity/driver.ts`
  `runState`, reference side only, on `mochi serve <capture>` (mochi 0.3.0) for each corpus
  capture. Third-party hosts are blocked, as in every parity run.
- The recorded runs also used a local reference (`reference: http://127.0.0.1:8000` in their
  `run.json`, with third-party hosts in each state's `blocked` list), not a live site. No live
  site was measured here: the descriptors come from the capture, and a live page may have
  changed since then.
- States: the `core` profile (`selectStates`). Depth 0 is every core state with no steps
  (document loads). Depth 1 is every core interaction state: menu, tab and popup clicks, hovers,
  and the 12-press Tab sequence.
- Two quantities are reported and kept apart:
  - **Step success** `s_k`: the share of depth-k states with no step error in one run (and, by
    steps, the share of steps without an error). This is what a single run measures.
  - **D27 oracle completeness** `kappa_k = 1 - |F_k| / |Q_k|`: `Q_k` holds the scheduled states
    of depth at most k (so `Q_1` includes the depth-0 states), and `F_k` those with a step error
    in either of two runs or whose abstraction alpha differs between the two runs. Alpha here is
    option 2's A2 (role, accessible name, expanded, selected, checked, open, hidden of every
    interactive element, sorted). It needs two runs, and a pair that agrees does not prove that a
    third run would.
- "Before" is the code at `cad859b` with its inventories, which are byte-identical in states to
  the recorded inventories. "After" is this branch with inventories regenerated from the same
  captures.
- The machine is shared with other agents. Load averages ran from 27 to 217 during the first
  round of runs and from 3.5 to 45 during the final ones, so every timing here is noisy, and
  step success on this machine is a distribution, not a single value (see "Load-dependent
  stalls").

## Diagnosis (code at cad859b)

For each failing state, the target step was replayed with the full Playwright call log, the
in-page probe (`find`, a shadow-piercing search, `elementFromPoint` at the click point, the
computed style of the target and its ancestors) and the capture's own evidence for the node
(`reconstruction/pages/*.json`: attributes, bounds, resolved styles). `describe()` and `find()`
agreed for every element that was found (`find(describe(e)) === e` in all probes).

| Site | Pointer states | Failing | Cause class (count of failing states) |
|---|---|---|---|
| Natural | 34 | 24 | **A. inert**: the target sits in a closed drawer, an `inert` ancestor in the capture and at run time; Playwright retries `element is inert` (24) |
| Microsoft AI | 42 | 39 | **B. absent in the closed world**: rendered by a blocked third-party script, whose custom elements never upgrade, so no element of any tag carries the name at run time. In the capture it has no box (24). **C. no box**: inside a closed menu (`display:none` ancestor; zero-size box; `element is not visible`) (6). **D. hidden in the first viewport**: inside a closed hover menu (`pointer-events:none`, opacity-0 ancestor); the pointer lands on page content behind it (`<x> intercepts pointer events`) (6). **E. off page**: a skip link at negative x, hovered; `element is outside of the viewport` (3) |
| Garden | 20 | 1 recorded; 2 to 7 per run here, by load | **F. scroll-revealed late**: `visibility:hidden` and `pointer-events:none` in the capture, 8,000+ px down the page. A scroll-driven story reveals it 1.1 to 18.4 s after `scrollIntoViewIfNeeded`, depending on CPU load, against a 5 s action timeout (`element is not visible`) |

Garden reveal latency, measured from scroll to Playwright-visible: 10 trials gave 1.1 to 3.7 s.
30 trials gave 2.3 to 7.5 s, 19 of them over 5 s. 6 trials at load average about 140 gave 7.1 to
18.4 s. The target became visible in every one of the 46 trials. Scrolling with the wheel instead
of jumping took 10 to 26 s to reveal it (8 trials), so it is not a cure.

The capture cannot tell class B from class C: both are controls with a zero-size box under a
`display:none` ancestor. Only the run-time probe separates them (class C exists in the served
page, class B does not).

Latent oracle bugs, with no corpus failure behind them (no corpus capture has a shadow root
ahead of a same-kind control: Natural and Microsoft AI have no shadow surfaces, Garden has one
open root per page holding one `role=alert` node at the end of the document, never scheduled):

- `describe()` gave controls inside an open shadow root `nth: -1`, so `find(describe(e))` was
  null, and `aria-labelledby` ids were looked up in the document instead of the control's own
  tree.
- Found in review: the first fix searched the light DOM before open shadow roots, but the
  capture (`src/source_capture.js`) writes shadow content inline, after the host's light children,
  and the inventory counts `nth` in that node order. With a shadow host ahead of a light control
  of the same tag, role and name, the two states named each other's element, so a real click
  would have gone to an element the state did not name. Controls in closed shadow roots (which
  the capture records through its `attachShadow` hook) were also counted although `find()`
  cannot see them.

## Fixes and schedule changes

Only classes F and the latent locator bugs are fixed. Classes A, B, C and E are taken off the
one-step schedule, not fixed; class D is named only.

| Class | What changed | Status | Where |
|---|---|---|---|
| A, C, E | The inventory derives no one-step state for a control the capture shows inert, without a box (zero-size box and `display:none` on it or an ancestor) or at negative page coordinates. Each is listed in a `one-step-unreachable` gap per route and viewport. A prior step (open the drawer or menu, focus the skip link) may reach it. | **descheduled** to the gap; scoring them needs depth-2 states | `inventory.ts` `reach()` |
| B | Same rule (it is boxless in the capture), same gap. The gap text says a boxless control may also be one that nothing renders in the closed-world copy, because the capture cannot tell B from C. | **descheduled**; not reachable by any step on `mochi serve` (a capture gap: the third-party header is not in the closed-world copy) | (inventory, as C) |
| D | Nothing. The capture shows the control hidden inside the first viewport, which is the same evidence as a control whose entrance reveal had not finished, so no static rule tells them apart safely. The step error names the class (`[<x> intercepts pointer events]`). | **named only**, still scheduled and failing | — |
| F | A pointer step (click or hover) whose target the capture shows hidden below the first viewport carries `timeoutMs: REVEAL_TIMEOUT_MS` (20,000 ms; the largest latency measured was 18.4 s at load average about 140). The action stays `ElementHandle.click()`/`hover()`; only that step's timeout changes. | **fixed** | `inventory.ts`, `driver.ts` `runStep` |
| locator | `find()`/`describe()` walk the document and open shadow roots in the capture's node order (an element, its light children, then its shadow root's children, depth first). The inventory counts `nth` over the same nodes: controls in closed shadow roots or frames get no state and a `not locatable` entry in the gap. A host's text leaves out its shadow children, and label ids resolve in the element's own tree, as at run time. | **fixed** (latent) | `collect.js`, `inventory.ts` `descriptors()` |
| all | A failed step names the last failed actionability check in Playwright's call log, or, when no check failed, the call-log line it stalled at (`[stalled: …]`). | diagnostic | `driver.ts` `withActionability` |

No step changed meaning. Every step is still a Playwright pointer action on the element the
state names: no JS `el.click()`, no keyboard substitute, no other element. The synthetic-page
tests assert `event.isTrusted` on the clicked element and assert refusals (inert, covered) stay
refusals. The check names come from playwright-core 1.65.1 `lib/coreBundle.js`, in the
`_retryAction` loop of ElementHandle (`element is not visible`, `element is outside of the
viewport`, `<x> intercepts pointer events`, `element is inert`, `element is not <state>`). See
also https://playwright.dev/docs/actionability.

## Step success, before and after (mochi serve, pinned shell)

Final runs: two runs of each code per site, all four concurrently per site, 2 workers each,
load average 3.5 to 45. Both runs of each code gave the same counts.

| Site | s_0 before | s_0 after | s_1 states before | s_1 states after (new schedule) | s_1 states after, old schedule | s_1 steps before | s_1 steps after |
|---|---|---|---|---|---|---|---|
| Natural | 18/18 | 18/18 | 16/40 | 16/16 | 16/40 | 22/52 | 16/16 |
| Microsoft AI | 18/18 | 18/18 | 9/48 | 24/42 | 9/48 | 15/60 | 33/54 |
| Garden | 18/18 | 18/18 | 24/26 | 26/26 | 26/26 | 32/34 | 34/34 |

"Old schedule" keeps the before denominator and counts a descheduled state as not passing. On
it, only Garden improves: the Natural and Microsoft AI gains in the new-schedule column are all
denominator.

- Natural: the 24 class-A states left the core run. The same 16 states pass before and after.
- Microsoft AI: 33 states left the core run (24 B, 6 C, 3 E), all failing before. Of the old
  schedule's 15 remaining states, the same 9 pass before and after. The core cap then admitted
  27 states that were skipped before: 15 pass, 12 fail with class D (closed mobile menu items).
- Microsoft AI after: 18 failing states, all class D (21 failed steps): 6 carried over and 12
  newly admitted.
- Garden: same 26 states; 18 states (8 of them in core) gained `timeoutMs`. The class-F states
  pass. The old code failed 2 of them (both carry `timeoutMs` now) in each final run, 7 in the
  first round at load average 100 to 217, and 6 at 32 to 43.

### Load-dependent stalls (class G)

A step can also time out with no failed actionability check: the hover or navigation itself does
not finish within its timeout on a loaded machine. The review found that the same targets,
hovered in isolation, succeeded, so this is a property of the run, not of the page.

| Run | Microsoft AI s_1 after | Class G states |
|---|---|---|
| Final runs here (2, load 3.5 to 45) | 24/42, 24/42 | 0 |
| First round here (load 27 to 217) | 24/42 | 0 |
| Review reproduction (3 workers, old and new concurrently, load 13 to 30) | 22/42 | 3: 2 hover timeouts, 1 `goto` timeout |

The review run's two hover errors carried no bracket, since no check had failed. Such a step
now ends in `[stalled: <last call-log line>]`, so it can be told apart from classes A to F in a
summary. `goto` errors come from page load, not from a step, and are reported as they are.

## D27 oracle completeness from two runs (after)

| Site | kappa_0 | kappa_1 | Step errors in Q_1 | Unsettled in Q_1 |
|---|---|---|---|---|
| Natural | 18/18 | 34/34 | 0 | 0 |
| Microsoft AI | 18/18 | 42/60 | 18 (class D) | 0 |
| Garden | 18/18 | 44/44 | 0 | 0 |

Before, from two runs of the old code: Natural 34/58, Microsoft AI 27/66, Garden 41/44.

The final pair found every state settled on Garden. In the first round, though,
`home.desktop1440.keyboard.tab12` had a different alpha in two runs, and the D27 challenge had
already found it alpha-nondeterministic across independent runs. So Garden's `kappa_1` is 44/44
on one pair and 43/44 on another. `J_1` is not publishable on Garden until several runs agree,
or until that state is excluded or made deterministic. Microsoft AI's `kappa_1` stays below 1
because of class D.

## Formerly passing states observe the same values

Over the states that passed in the first old run, comparing observations of an old run against a
new run (old/new), two old runs (old/old) and two new runs (new/new):

| Site | States | A2 alpha equal (old/new, old/old, new/new) | Focus order equal | Reached scroll equal |
|---|---|---|---|---|
| Natural | 34 | 34, 34, 34 | 34, 34, 34 | 34, 34, 34 |
| Microsoft AI | 27 | 27, 27, 27 | 27, 27, 27 | 27, 27, 27 |
| Garden | 42 | 42, 42, 42 | 42, 42, 42 | 39, 37, 38 |

The old/new agreement is at least the old/old and new/new agreement in every column. This
compares these three observations only, not the full collection, and rests on one pair of each
kind.

## Fixtures

- Parity example: every scheduled step of every state passes, reference and candidate, for the
  equivalent-markup candidate and all ten variants. That gives s_1 = 1 over its four interaction
  states (`menu.open`, `menu.escape`, `hover.docs`, `keyboard.tab4`). Asserted in
  `parity-browser.test.ts`.
- Synthetic pages, one per cause class: shadow-root control, three same-named controls (nth 2),
  delayed reveal with `timeoutMs`. All three are clicked, with trusted events, so s_1 = 3/3.
- The negative controls are refused with their named check: inert, covered, and the delayed
  reveal with the 5 s default.
- `find(describe(e)) === e` holds for every element of the synthetic pages and the two parity
  fixture pages in Chromium. It holds for every element of 150 generated DOMs in happy-dom, with
  duplicate names, labels and nested open shadow roots, and `find` never returned an element
  that `describe` calls differently.
- `find(inventory descriptor)` is the element the capture recorded, for every control of 150
  generated DOMs with open and closed shadow roots, captured by the real `src/source_capture.js`
  in happy-dom; closed-root controls get no state and `find` returns null for them.
- Mutations caught by these properties: `find()` falling back to the first match, ignoring shadow
  roots, ordering light DOM before shadow content, ordering shadow content before light children;
  the inventory treating closed roots as open, counting `nth` over unlocatable nodes, including
  shadow text in the host's name, or resolving label ids in the document.
- The agent fixture shops (`origin/feat/agent-fixtures`) were not run: they are not on this
  branch and have no inventory.

## What remains

- Microsoft AI s_1 < 1 because of class D (18 states). Scoring those controls needs depth-2
  states (open the menu, then click), or a capture taken after the page reached rest that can
  rule out an unfinished entrance reveal.
- Classes A, C and E (24 Natural, 9 Microsoft AI states) are descheduled, not measured. They
  need depth-2 states before D27 can count them.
- Class B (24 Microsoft AI states) is a capture gap. The closed-world copy does not contain the
  third-party header at all, so no step sequence on `mochi serve` reaches it.
- Class G makes step success on a shared machine vary from run to run; publish it with the load
  and the number of runs.
