# What the controls of a page do, and what scrolling it does

A snapshot has a page as a visitor first sees it. What a menu holds, what a tab shows and how a
dialog looks is often not in it, because a script adds that on use. So mochi also opens the
controls of every captured page, one after the other, and writes down what each one does.

```sh
mochi clone https://example.com -o captured --source-evidence --max-pages 3
mochi operate captured
```

`clone --source-evidence` does it on the site, at the end of the capture. `--controls 60` sets how
many controls it opens on each page and size (40 unless given), and `--controls 0` leaves them all
alone. `mochi operate <capture>` does it later, on the copy of the site in a capture: for captures
made before, or to try again. What a control fetches from the site is there on the site only, or if
the capture has its answer. A second run replaces the files of the first.

`mochi semantic --assemble` uses what it finds
([Controls that change their look](semantic-conversion.md#controls-that-change-their-look)), and
`mochi check-evidence` holds every file against its snapshot.

## What happens to a control

Every page is loaded once more for it, at every captured size, in a browser profile of its own. The
snapshots stay as they were. While a site is cloned, it is the document of the first visit that is
loaded again, with the cookies that came with it. mochi waits for the page to come to rest, scrolls through it once and
gives its elements the numbers they have in the snapshot. When less than 70% of them are there, the
page is not the captured one and nothing is recorded. Then it watches the page for a moment: what
moves by itself is nobody's doing.

Then, for each control:

1. The pointer goes onto it and waits until nothing moves. What is different now is what hovering
   does.
2. The pointer leaves, and the page has to be as before.
3. It is clicked, and the pointer leaves. What is different then is what a click does.
4. mochi looks for the way back: the member of the control that was on before, the same control
   again, Escape, a click beside it, a button that closes, or some seconds of waiting. That way is
   recorded too: it says whether a click toggles something, shows it for a moment or for good.
5. Up to ten controls in what it shows are operated the same way, but not those in what these show.
   When one of them closes it, it is opened again for the next.

The page is back when the control is as it was, nothing that came is in sight, and nothing that was
in sight is gone. What a script leaves behind does not count: a style that changes nothing, or a
window that is only hidden, which is recorded again for every control that shows it.

What changes at once when a control is clicked, or stands beside it, is its doing. Something that
comes later and elsewhere may come by itself, so the control is clicked a second time to see whether
it comes again. When an effect cannot be undone, the page is loaded again, up to eight times in all.

A site is asked for one page after the other, and after the pause that its `robots.txt` asks for.
On this machine, for `mochi operate` or a site on `localhost`, three pages are open at a time.

**Controls** are the visible buttons, tabs, switches, checkboxes, radio buttons and comboboxes, and
everything with `aria-expanded`, `aria-haspopup`, `aria-pressed` or `popovertarget`. Links in a
header or a navigation are hovered, as they may open a menu.

**Operating a control only reads from the site.** From the moment a page has loaded:

- Links are not followed, and forms are not sent. A window or a tab that the page opens is closed
  before it has asked for anything.
- No request but `GET`, `HEAD` and `OPTIONS` goes out, and nothing is said on a WebSocket. That holds
  for the frames of the page and for its workers too. The addresses that were asked for otherwise
  are listed with the control, since what it shows without an answer may not be what a visitor sees.
- Nothing is downloaded or put on the clipboard. What would have been copied is recorded.
- Entries of a menu are not chosen, whether the page says that it is a menu or it only is a list of
  buttons that a click shows. Bars and windows that ask for consent to cookies are not answered.

This is not the whole of a visit. What a page sends by itself **while it loads**, such as a count of
its visitors, goes out as it does for everybody, and for this the page is loaded up to eight times
at each size. A site that changes something when it is only read, with a `GET` behind a button, is
changed by it. `--controls 0` operates nothing.

**Each control is operated once.** One that is there at several sizes is operated at the largest
where the pointer reaches it, and one in the header, the footer or the navigation of the site on the
first page that has it. When two buttons of a kind do nothing, the others of that kind are not tried.
One page at one size gets two minutes.

**A problem stays where it is.** When a control fails, or shows more than a file can hold, the reason
is noted and the others go on. When a page cannot be operated, its snapshot stays as it is.

## What is written

`reconstruction/states/<name of the snapshot>`, one JSON file for each page and size:

| Field | What it holds |
| --- | --- |
| `snapshot_sha256` | The snapshot whose node numbers are used. After a new capture the file is refused |
| `source` | `live` for the site, `replay` for the copy |
| `nodes`, `styles` | The elements and texts that only a control brings, with computed styles and boxes. Their numbers go on after those of the snapshot |
| `states` | What each control did, one entry for hovering and one for clicking |
| `skipped` | The controls that were not operated, or do nothing that can be written down, each with the reason |
| `issues` | What went wrong with the page as a whole |

A state names its `control`, the `action` (`hover` or `click`) and, for a control in a menu or a
dialog, the state it is `within`. Then follow the differences: nodes that were `added` or `removed`,
attributes that `changed`, `texts` with another value, and radio buttons and checkboxes that are
`checked` now. `bounds` is the box of the control at that moment.

| Field | What it says |
| --- | --- |
| `ends` | What brought the page back: `leave`, `again`, `escape`, `outside`, `{"by": 41}` for another control, `{"itself": 2000}` for that many milliseconds, or `never` |
| `closes` | The control closes what `within` shows. If `unplaced` is not 0, it shows or changes something else as well |
| `copied` | The text it copies |
| `left` | The address it leads to, which was not opened |
| `refused` | Requests that were not sent |
| `unplaced` | How many changes could not be told in the numbers of the snapshot |
| `seen_on` | The page with the same header or footer on which it was seen |

## What scrolling a page does

Many pages show and move things only while they are scrolled. So every page is loaded once more, at
every size, and scrolled to its end and back. mochi stops every 50 pixels (every 100 on the way
back, and at 2, 12, 28 and 50 pixels for headers that change at once), waits until nothing moves,
and writes down which elements look different, how long that took to begin and to end, and what each
canvas draws. `--no-scroll`, for `clone` and for `operate`, leaves it out. `mochi operate <capture>
--controls 0` does only this.

One page at one size gets six minutes for the way down, up to 100 seconds more for drawings that go
on moving, and two minutes for the way back. A page that needs more is recorded as far as it went, with `whole: false`. Pages are scrolled one after the other,
since time is measured.

Before it scrolls, mochi waits for as long as the longest timer of the page between one and ten
seconds: what a slider does by itself is no effect of scrolling, for its other slides either. A page
whose scrolling fails is recorded too, with the reason under `issues` (`not_scrolled`). So is a page
in which something else is scrolled instead of it, such as `<main>` with its own scrollbar
(`scrolls_inside`): what that does is not recorded. Over 20,000 changes, 64 canvases or 16 MiB
the rest is left out (`too_much`).

`reconstruction/motion/<name of the snapshot>` is one JSON file for each page and size:

| Field | What it holds |
| --- | --- |
| `tracks` | A property of an element, or a custom property that a script writes on it: the value at each place where it changed, on the way `down` and `up`, with the milliseconds of `delay` and `duration`; `kept` where an animation keeps the value when it is over |
| `boxes` | Where these elements and the ones around them stand while the page is at its top |
| `canvases` | What each canvas showed: `frames` of shapes at places of the page, or a `picture` and `why` there are no shapes. `alive` ones move by themselves: this is one moment of them |
| `moving` | The drawings (`<svg>`) that a script goes on moving although nobody scrolls: from which place `y` on, and what each shape does until that repeats. No `parts` where nobody found out how it does |
| `bottom`, `whole`, `back` | How far the page was scrolled, whether that is its end, and whether it was scrolled back to its top |
| `restless` | How many properties change all the time, whether somebody scrolls or not. They are left out |

A value that only follows from a custom property on an element around it is left out as well: the
stylesheet says it. Canvases are heard while they draw, so lines and circles are recorded as such.
WebGL, pictures, text, gradients, filters, `evenodd` and clipping are not shapes: such a canvas is
kept as a picture of how it was when it first came into sight. The browser gives nobody a picture of
a canvas with an image of another site on it, so that one stays empty, and the report says why.

Drawings that go on moving are looked at every 40 milliseconds until they repeat, for 24 seconds at
most, and 100 for all those of a page. Rays that turn look the same as soon as each is where the
next one was, so they repeat long before a turn is done. Dots that come and go repeat when they come
again, or a little later, when the lines that they run on are back in place. Shapes that the page
adds for it, such as those dots, are recorded with their paint. While a drawing moves, a frame of the
page counts for 50 milliseconds at most, however long it takes: looking makes a page slower, and many
scripts leave out a part of a long frame. The place where a drawing begins is known to 50 pixels, so
a project may play it a frame or two early or late. A drawing
stands still if more than 400 shapes move or an element other than a shape is among them.

What is not seen: other elements that a script adds or removes on the way, texts that count up,
changes of `::before` and `::after`, what depends on how fast somebody scrolls, round corners where lines on
a canvas meet, and what a page scrolls inside of it.

## What it does not see

- Anything inside a shadow root or a frame.
- What choosing an option, a menu entry or a day of a calendar does, and what happens to a text that
  is typed. Nothing is dragged, and the keyboard is only used for Escape.
- The styles in between: a panel is recorded once it has come to rest.
- What starts later than about half a second after a click, unless the page still loads something
  for it, and what a control does the second time: of a button with three looks, the first.
- The order of a list. A button that only sorts one is listed as skipped.
- What changes without a control, such as a carousel that moves by itself. It is told from the
  effects by watching the page first, which can miss something that moves rarely.
- What only a visitor who is signed in would see.
