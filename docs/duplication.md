# How close is a copy?

One command takes a site, rebuilds it, and says how much of it the copy has: the look, what its
controls do, where its links lead, and whether a person can work with the source.

```sh
bun install --cwd benchmarks --frozen-lockfile
cargo build --release
bun benchmarks/src/duplication/cli.ts --site https://example.com/ \
  --mochi target/release/mochi --out .mochi/duplication/example
```

It clones the site, which also [opens its menus, tabs and dialogs](operate.md) to see what they
hold, rebuilds it once with the captured CSS and once with Tailwind classes, installs and
type-checks both projects, builds the second, serves it beside the capture, and opens both in a
browser. A step that fails ends the run; its output is under `logs/`. The result
is `report.md`, `report.json` and `pictures/` in the new folder that `--out` names. Exit code 0
means that every target is met, 1 that one is not, 2 that the options make no sense.

The browser is the one that `playwright-core` installs, or the one that `MOCHI_CHROME` names.

| Option | What it does |
| --- | --- |
| `--site <url or folder>` | Start from a site, or from a folder of files with `--start /page/` |
| `--capture <folder>` | Start from what `mochi clone --source-evidence` saved |
| `--project <folder>` | Only compare a project that is already installed and built |
| `--pages 3` | Clone at most this many pages |
| `--viewports 375x812,768x1024,1440x900` | Sizes to capture and compare; controls are tried at the first and the last |
| `--controls 12` | Try at most this many different controls per page |
| `--jobs <n>` | Comparisons at the same time; one per processor unless given |
| `--known-gaps <file>` | Misses that are known; see below |

## Targets

| Check | Target | How it is measured |
| --- | --- | --- |
| Pages | 100% | Of the captured pages, those that the project has a route for; the report says why one was left out |
| Look: pixels | 90% | Of the pixels painted on either side, those within 24 of 255 in every channel |
| Look: text | 95% | Of the characters the original shows, those within 4 px of their place |
| Behaviour: controls | 90% | Of the hovers and clicks that change the original, those that do the same on the copy |
| Behaviour: links | 90% | Of the links the original shows, those that the copy shows under the same name and that lead to the same place |
| Legible: components | 90% | Of the HTML elements, those written in a named component instead of a page |
| Legible: classes | 90% | Of the classes, in the markup and in constants called `…ClassName`, those that are Tailwind utilities with a named value |
| Legible: once | 0 | Headers, footers, navigations and components that are written again in another file |
| Legible: length | 300 lines | The longest `.tsx` file |

There is no overall score. Nothing to measure is a miss, except that a page can have no controls or
no links.

**Look.** Every page is looked at in up to eight places, from top to bottom, at every size. Both
checks take the worst place: an average would let a long easy page hide a broken section. When one
of the two pages goes on below the last place, as a page that loads more while it is scrolled does,
its bottom is one more place. Both stand at exactly the same height, and below its end a page is
empty. Background in the original's most common colour on both sides earns nothing.

**The same moment.** What moves by itself has to have come as far on both. So the time of these pages
goes by frames, whatever the computer has to do meanwhile, and stands still while a picture is taken.
The original goes ahead. The copy is taken along the same path at the same frames, which matters for a
site with smooth scrolling, gets the same turns of the wheel, and is photographed at the same frame. This
holds for what a script moves with `requestAnimationFrame`. Animations of CSS, videos and timers go by the
real time.

**Text** counts as shown when a visitor gets to it by scrolling down. What is transparent, cut off,
in a closed `<details>` or waiting beside the page is not shown.

**Controls.** Each one is hovered and then clicked, on pages that are opened for it alone. An action
changes a page when

- words appear or go,
- the control reports another state: expanded, selected, pressed or checked,
- it leads to another address, or
- at least 1% of the viewport looks different, outside the control's own box.

The copy does the same when it leads to the same address, 80% of the texts that appear or go are the
same, and every state that changed has the same value. Where no words change, 80% of the pixels that
the action changed on either side have to look the same after it. What is not the same is tried once
more. The first try stands when the original does nothing in the second.

**Links** are read at every place of a page, by their name and by where they lead: a path of the
site, or the full address of another one. They are not followed.

**Written again** means that a header, footer or navigation says 80% the same as one in another file,
in words, links and components. A component is also written again when one of the same file name is
built the same way and only says something else: one component with props would do. Under another
name it has to say the same.

Both sites are told that it is the time of the capture, so that a page that says what day it is says
the same on both. While two pages are compared, no other host is asked for anything. A control that
leads to another site or opens a tab is stopped there, and what counts is where it would have led.

## Reading the report

**Itself** compares the original with a second visit to itself. A video or an animation differs on
every visit, and even a perfect copy would miss the target there. The second visit gets the turns of the wheel
at the same frames and scrolls as it does itself. So a place counts for what the
copy reaches of what the second visit does: 45% where the original gets 50% is 90%. Where it gets
less than 25%, a good copy cannot be told from a bad one, and the place is not judged.

**As captured** compares the texts of the original, and where they stand, with those of the visit
that the copy was made from. `mochi clone --source-evidence` keeps the document of the first visit
for all sizes and for the saved file, so that a site that shuffles its cards on every request, or
tries two headlines, is one page. Captures from before did not, and a script can still choose anew.
A place where less than 90% of the characters match is not judged. A place without text goes by those of the whole page. Nor is a
link judged that the original did not have in that visit. The report counts what was not judged.

**Alike after it** is the look after a hover or a click, of the pixels that it changed. Where words
change too it is there to find what went wrong and decides nothing.

`--known-gaps` names a JSON file with the misses that are already known:

```json
{ "why": "pages are not split into sections yet", "values": { "components": 50.6 } }
```

A check that misses its target passes as long as it is no worse than recorded there. When a
change makes it better, record the new value.

## What it does not see

- What is wrong in a place that is not judged. The report still gives its value; look at its
  pictures.
- Words that only the copy shows. They count for the pixels, not for the text.
- How a page moves between two places, the keyboard, forms, and a second click on the same control. The
  places it stops at are compared once everything there has come to rest.
- Controls and links inside a menu that has to open. Only what shows at first is tried.
- How little a copy is behind. Thin lines that turn count as different as soon as they are a pixel off,
  which is one frame or two.
- A hover or a click that changes only the control itself, such as its colour, or less than 1% of the
  viewport, and neither words, state nor address.
- The look after an action on a page that never comes to rest, such as one with a video. Words,
  states and addresses count there too.
- What starts later than half a second after a hover or a click, and what a control does on the copy
  when it does nothing on the original.
- What the page that a link leads to looks like, unless that page was cloned as well.
- WebGL scenes after their first three seconds. A software renderer needs the whole processor for
  them, on both sides.
- What the capture misses, and pages that were not cloned. The original is the capture, not the
  live site, which may have changed since. Only `--site <folder>` compares with the site itself.

[Parity](parity.md) is stricter and answers another question: it compares every element and names
each difference. Use it to find a cause, and this to see how far a site is.

## In CI

CI runs the command on `tests/fixtures/site`, with
[recorded misses](../benchmarks/fixtures/duplication-gaps.json) for legibility, and attaches the
report to the run. That site is small and made for the purpose. A pass says that a change broke
nothing it can see; it says nothing about how close the copy of a real site is. Measure real sites
by hand, and do not commit their captures.
