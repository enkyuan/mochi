# Next mochi-web release — publication held

The prepared [0.3.0 notes](0.3.0.md) are unpublished. Whole-page parity regressions
in the Natural, Infinite Garden and Microsoft AI qualification projects remain open. Passing
isolated geometry, route health, and build checks did not establish complete
semantic conversion. Do not publish until the missing source structure, scroll
choreography, and responsive variants are restored and qualified.

Every crates.io publication must have a matching GitHub release at the same package
commit; follow [releasing.md](../releasing.md).

Additional unpublished changes:

- `mochi semantic --assemble` rebuilds both states of a control: accordion and disclosure panels,
  tab panels, pressed toggles, dialogs and `<details>` show their content when operated, also where
  only its position ties the content to its buttons. Translating a page is 4 to 10 times faster.
- A rebuilt project is laid out to be read. What pages share, such as the header, menus and footer,
  is one component under `src/components/shared/`; blocks that repeat are components with props;
  pages are lists of named sections; no file is longer than 300 lines. Every component is put back
  in its place and compared with the markup as first written, so the pages show the same. See
  [How the source is laid out](../semantic-conversion.md#how-the-source-is-laid-out).
- `mochi clone --source-evidence` also opens the menus, tabs, dialogs and other controls of every
  page, up to 40 per page and size, and records what each one shows and changes. It takes longer
  for that; `--controls 0` turns it off. `mochi operate <capture>` does it for a capture that
  exists, on the local copy of the site. See [operate.md](../operate.md).
- `mochi clone --source-evidence` and `mochi operate` also scroll every page to its end and back, and
  record what that shows, moves and draws; `--no-scroll` leaves it out. `mochi semantic --assemble`
  writes it as named motions (`data-motion`, `src/motion/`) and draws the canvases of a page. Before,
  everything stayed as it was at the top of the page. See
  [What scrolling a page moves and draws](../semantic-conversion.md#what-scrolling-a-page-moves-and-draws).
- `mochi clone --source-evidence` asks for the document of a page once and uses it for every size,
  for the controls and for the saved file. A site that shuffles its cards on every request was
  captured in another order each time. Capture such a site again to get one page.
- An `<svg>` drawing that a script goes on moving, such as rays that turn with dots on them, moves on
  in the rebuilt site (`data-moving`, `src/lib/moving.ts`). Before, it was a picture of one moment.
  A clone takes up to 100 seconds longer for each page and size that has some.
  A long frame counts only in part while such a drawing is recorded, so a slow page does not upset
  what is played. A capture that was scrolled before has to be scrolled again for that (`mochi operate
  <capture> --controls 0`).
- What shows and hides a few times on a long page keeps doing so where the way back up does it at
  other places. Before, it could be left out as something that beats by itself.
- What appears when it comes into sight and fades with the scrolling later on has a motion for each.
  Before, both were one that followed the scrolling: a text was half visible where the site shows it
  at once, and disappeared too early on the way up.
- What shows and hides several times on the way down, and appears more than three seconds after the
  page came to its place, is written as a motion if the way up takes it back there. It was left out
  as something that has a beat of its own, and the last card of a long row stayed empty.
- Elements that are alike and stand in another order at another size are matched by what they say.
- Where several elements appear at the same height of the window, that height is worked out from all
  of them. The place of one alone is known to 50 pixels; three or four motions become one.
- The comparison photographs both sites at the same frame, after scrolling the copy along the path that
  the original took. Before, what moves by itself had come further on a site with smooth scrolling.
- The comparison takes the address of the project from what its server says. Another program that had
  taken the port could be compared instead.
- The comparison tells both sites that it is the time of the capture, and scrolls to a place without
  going past it. What appears a little further down was there in some runs and not in others.
- Links, pictures and texts that two components say in different looks, such as a footer of the home
  page and the one of all others, stand once in `src/data/`, and each component says how they look.
- Lines of an `<svg>` that a script draws for the size of the window have the right shape at every
  captured size, and an element that a page only has at one size is hidden at the others. Elements
  that are alike are matched between sizes by their classes, `data-*` attributes and text.
- Pages are captured and recorded with a mouse on every machine. On a server Chromium has none, and a
  site that asks for one (`(hover: hover)`) showed what it has for touch screens.
- A `<picture>` that shows another file at another size has a `<source>` for it.
- Container queries of a site work in the rebuilt project: `@container (min-width: 28rem)` becomes
  `@min-[28rem]:flex-row` on the element and `@container` on what it asks. Before, an element kept
  the look it had in the capture, whatever room it had. See *Container queries* in
  [tokens.md](../tokens.md).
- Classes that three or more elements of a file share go by a name at its top, and the four lines of
  a named grid area are one class.
- `mochi semantic --assemble` writes what was recorded: content that only appears on use, such as a
  menu fetched on hovering, a "Copied!" or a list that turns into tiles. AlertDialog, Checkbox,
  Combobox, Field, Menu, Menubar, Popover, RadioGroup, Select and Tooltip are Base UI components in
  the project; before, they were recognized and left as plain markup. The browser's own `<dialog>`,
  `popover` and `<details>` stay what they are, and open without a script.
- A search that a page loads when its button is first used opens as a dialog, a sidebar behind a
  menu button on phones slides in and closes again, and a menu whose height a script sets has that
  height. Before, the three did nothing in the rebuilt page.
- A dotted or dashed line on one side of an element no longer draws lines on its other sides, and
  custom properties that an element inherits are not written on it again.
- While controls are operated, a page can only read from its site: requests that change something,
  messages, downloads, new windows and leaving the page are stopped, and consent banners are left
  alone. A problem while operating never costs the capture.
- Questions without elements around them, tabs without roles, filter chips, dialogs that a page
  keeps in its markup, a tip on a button that also opens something, options and menu entries in
  groups or with marks, and fields that take several choices are recognized too. Several buttons can
  open one dialog, and chosen values reach the form around them.
- What a page says is only ever text in the project: a name or a label can no longer become code.
  Names in other scripts are spelled out in Latin letters (new dependency: `deunicode`).
- What a control changes is written for the screen widths at which it does, also in a pseudo-element
  that only some widths show, and reaches what other controls added to the page.
- `::placeholder`, `::marker` and `::backdrop` rules of a site reach the rebuilt page.
- `mochi clone` slows down when a site answers HTTP 429 and stops asking one that keeps refusing.
  An error or bot-check page can no longer be saved as one size of a page that was real before.
- A wait that a site asks for holds until it is over: a second refusal that asks for a longer one
  counts, and the files of a site that refused eight pages in a row are asked for after the wait it
  named. If that is more than ten minutes, the clone lacks them and lists them under `failures`. A
  `Sitemap` or other line between the `User-agent` lines of a `robots.txt` no longer ends the group
  (RFC 9309), so `Disallow` and `Crawl-delay` below it apply. mochi may leave out pages it took before.
- What appears on scrolling is shown on a page that fits its window, where nothing can be scrolled.
  Before, it stayed invisible in a tall window.
- Pictures from an image service (`/_image?href=…&w=900`, `/_next/image?url=…`) keep one file per
  picture and size; before, every address with the same path showed the first picture. A relative
  `url(..)` in a stylesheet is resolved from that stylesheet.
- `mochi clone --source-evidence` also copies the pictures, fonts and media that a page takes from
  other hosts, and a rebuilt page serves them itself. Trackers, scripts and stylesheets of other
  hosts are not requested; what could not be copied is under `failures` and stays a link.
- Rebuilt pages keep the spaces and line breaks that `white-space` keeps, as in code samples, and
  no-break spaces at the end of a text.
- Gradients of a site made with a Tailwind before 4 show again: its `--tw-*` names no longer meet
  the ones that Tailwind 4 registers in the project.
- Two controls with the same class or label are both rebuilt, each with its own content; the second
  is named after the heading above it or after what it says. Before, it stayed plain markup that did
  nothing, or showed the content of the first.
- The parts of a rebuilt control keep the element, the link and the name that the page gives them: a
  pane that is a link keeps its address, a tab that is a list item stays one, and a tab list or
  switch named by a heading keeps that name.
- Repeated sections that share a component keep their own `id`, so a list of contents leads to each
  of them. Before, all had the same one.
- A text that a script split into pieces (`$`, `10`, `.50`) is one text again, without spaces between
  the pieces, and a `<textarea>` starts with every character it held.
- A fallback font that is not installed (`src: local("Arial")` only) no longer marks a capture
  incomplete, and neither does a picture the site itself answers 404 for. Both are listed as notes.
- A rebuilt switch keeps its knob, and a native checkbox with that role stays a checkbox.
- Attribute values are written the way React's types accept them (`aria-valuenow={3}`), and values
  outside those types are passed on as captured. Before, a project with one failed its type check.
- One command reports how close a copy is: [duplication](../duplication.md). It rebuilds a site,
  type-checks and builds the project, and holds matching pixels, text in place, what hovers and
  clicks do, where links lead, and the legibility of the source against targets. CI runs it on the
  test site.
- Reconstruction benchmark suite with separate measurement categories, missing-case
  denominators, exact pixel differences, repeatability checks, and source/build hashes.
- Calibrated regression fixtures, including one-pixel, typography, asset, SVG,
  behavior, route, overlap and uncaught-exception failures.
- React Doctor scanning against explicit generated source files; incomplete scans
  cannot pass. Existing-project measurements are distinguished from fresh CLI output.
- Offline parity contracts reject missing states, changed inputs, unresolved coverage
  and reused report paths.
- Explicit Motion import policy and a stable shared preference context. Transitive
  upstream dependencies retain their package names; generated application imports
  use `motion`, `motion/react`, or `motion/react-m`.
- `mochi clean` lists regenerable build output in a workspace and removes it with `--apply`;
  `--runs` adds old parity runs and logs. An old run is removed whole, unless it holds the newest
  build that `--keep-latest` keeps or a cargo target that a build is using. See
  [workspace.md](../workspace.md).

These checks expose unresolved regressions. They are not a whole-site accuracy
claim and do not remove the publication hold.
