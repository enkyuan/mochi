// Scrolled end state of a page, measured in a real browser.
//
// Many pages hide content at load (opacity 0, visibility hidden, a scale or offset) and reveal
// it with a script while the visitor scrolls. A capture taken at load has the hidden state; this
// records, per element, which of its visual properties differ between "just loaded" and "after
// scrolling the whole page top to bottom", so the translated styles can start in the state a
// visitor ends up seeing. Run it in the page the capture was taken from (same viewport):
//
//   Playwright:  await page.addScriptTag({ path: 'scripts/tokens/collect-scrolled-state.js' });
//                await page.evaluate(() => collectScrolledState())
//   Browser pane `javascript_tool`: paste this file and call `await collectScrolledState()`
// (the whole file: the function alone lacks `elementPaths`, `visibleAtEnd` and `summarize`).
// collect-scrolled-state.mjs loads this file into its own headless page and uses the same
// `elementPaths`, `visibleAtEnd` and `summarize`.
//
// Elements are named by their child-element path below <body>, ignoring tags a capture does not
// record (script, style, noscript, template, link, meta, by local name in any namespace like
// `omit` in src/source_capture.js: an inline SVG's <style> is skipped too), so the result can be
// matched to the capture's DOM without relying on indices. Only light-DOM children are walked:
// what a capture records inside a shadow root or a frame comes after them and is not measured.
// The scroll is a continuous ramp: scripts that drive reveals from the scroll position (Lenis,
// GSAP ScrollTrigger, a custom loop) need to see it move, not jump. Idempotent; scrolls back to
// the top when done.
//
// Output (`reconstruction/scrolled/<page file name>`):
//   { version: 3, viewport: "1440x900", scroll_height, elements,
//     changed: [[path, tag, firstClass, { property: [atLoad, atEnd], ... }], ...],
//     shown:   [path, ...] }
// `shown` lists the elements a visitor sees at the end of the scroll: displayed, not faded out or
// hidden themselves or through an ancestor, with some size, and not part of a fixed/sticky layer
// (a pinned finale or a story stage is a moment of the scroll, not part of the page's flow). A
// translation starts these elements in the state they end in, read from their `changed` entries
// (`Snapshot::attach_scrolled`); the entries of elements that are not shown are for people.
// `shown` is tested once, with the page at the bottom: a page that hides again what the visitor
// has scrolled past (sections that fade out behind them) lists almost nothing, and then almost
// none of its measurement is used. Nothing is sampled on the way down, unlike the "ever visible"
// count of measure-text-visibility.mjs.
//
// collect-scrolled-state.mjs adds three optional fields to the same format (a file without them
// still loads, as source "unknown"): `source`, `env`/`envKey` and `completeness` (where it was
// measured and whether the scroll reached the end; see that script), and `trace`, a forward and
// reverse ramp: the page is wheel-scrolled down, sampled at every step, then back up to the top.
//   trace: { wheel, frameMs, resolution, drift, dom: { added, removed, detached },
//            entries: [ { path, first, kind, flips, classes, attributes, inline, writers, owner }, ... ],
//            owners: { path: { tag, classes, attributes } } }
// `resolution` bounds the error of every `first` below, in px, from the positions the page
// reported (the widest scroll between the start of one step and the sample of the next); `drift`
// is the most the page moved by itself between a step's start and its sample: 0 under native
// wheel scrolling, where two runs give the same trace, and positive under a smooth scroller,
// whose offsets (and so the trace bytes) vary with frame timing from run to run.
// One entry per element whose traced properties ever differed from their load value:
//   first       scrollY of the first step (on the way down) at which they differed, or null
//   kind        "once" (still changed when back at the top), "reversible" (changed at the bottom,
//               back to the load value at the top), "transient" (changed on the way, not at the
//               end) or "animated" (changed before the scroll started: time-driven, not scroll-driven)
//   flips       [[scrollY, leg, on], ...]: every step at which "differs from load" switched (leg is
//               load (a second sample before the ramp), down, end (the wait at the bottom), up or
//               top), at most MAX_FLIPS. Values are compared as rendered: identity transforms
//               count as none.
//   classes     [[token, "+" | "-", scrollY, leg], ...]: the first time each class token was
//               added or removed on the element itself
//   attributes  [[name, scrollY, leg], ...]: the same for other attributes (not class or style)
//   inline      { property: [at load, at the bottom] } for inline declarations that differ
//   writers     what wrote the change, as far as the trace sees it: "animation:<name>" (a CSS
//               animation), "transition:<property>", "waapi" (an Element.animate or other script
//               Animation) and "inline" (a style attribute write)
//   owner       [path, via]: the nearest element at or above this one whose class ("class") or
//               other attributes ("attribute", "custom-element" for a tag with a hyphen) changed
//               within two wheel steps of this element's first change; [path, "inline"] when
//               there is none and only its own style attribute was written;
//               null when the trace saw no toggle (a script Animation, a scroll timeline); an
//               owner without an entry of its own is listed in `owners` with its toggles
// Paths are those of `changed`. The bottom of `changed` is the end of the downward leg.
async function collectScrolledState(options = {}) {
  const {
    step = 40, // px per frame of the ramp
    frameMs = 45,
    settleMs = 2500, // wait at the bottom for transitions to finish
    loadMs = 2500, // wait after load before the first sample
    properties = [
      'opacity',
      'visibility',
      'display',
      'transform',
      'translate',
      'scale',
      'rotate',
      'clip-path',
    ],
  } = options;
  if (document.visibilityState !== 'visible') {
    // Background tabs throttle timers and animation frames: scroll-driven scripts would not run
    // and the result would be the load state again.
    throw new Error('collectScrolledState: the page is not in a visible tab');
  }
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const { all, paths, names } = elementPaths(document.body);
  const read = () =>
    all.map((el) => {
      const cs = getComputedStyle(el);
      return properties.map((p) => cs.getPropertyValue(p));
    });
  window.scrollTo(0, 0);
  await sleep(loadMs);
  const atLoad = read();
  let y = 0;
  const started = Date.now();
  while (y < document.documentElement.scrollHeight && Date.now() - started < 120000) {
    y += step;
    window.scrollTo(0, y);
    await sleep(frameMs);
  }
  await sleep(settleMs);
  const atEnd = read();
  const shown = visibleAtEnd(all, paths);
  const scrollHeight = document.documentElement.scrollHeight;
  window.scrollTo(0, 0);
  return summarize({
    viewport: `${window.innerWidth}x${window.innerHeight}`,
    scrollHeight,
    properties,
    all: names,
    atLoad,
    atEnd,
    shown,
  });
}

// Every element below `body` that a capture records, in document order, with its child path
// (`Snapshot::attach_scrolled` walks the capture's element children by these indices) and its
// `[path, tag, firstClass]` name.
function elementPaths(body) {
  const ignored = new Set(['script', 'style', 'noscript', 'template', 'link', 'meta']);
  const all = [];
  const paths = [];
  (function walk(parent, path) {
    let i = 0;
    for (const child of parent.children) {
      if (ignored.has(child.localName.toLowerCase())) continue;
      const p = path ? `${path}.${i}` : String(i);
      all.push(child);
      paths.push(p);
      walk(child, p);
      i += 1;
    }
  })(body, '');
  const firstClass = (el) => {
    const c = typeof el.className === 'string' ? el.className : el.getAttribute('class') || '';
    return c.split(/\s+/).filter(Boolean)[0] || '';
  };
  const names = all.map((el, i) => [paths[i], el.tagName.toLowerCase(), firstClass(el)]);
  return { all, paths, names };
}

// Which elements are visible to a visitor right now: no ancestor-or-self display none, opacity
// below 1%, own visibility hidden, a size, and none of them fixed or sticky.
function visibleAtEnd(all, paths) {
  const out = [];
  all.forEach((el, i) => {
    let ok = true;
    for (let e = el; e && e !== document.documentElement; e = e.parentElement) {
      const cs = getComputedStyle(e);
      if (cs.display === 'none' || parseFloat(cs.opacity) < 0.01 || cs.position === 'fixed' || cs.position === 'sticky') {
        ok = false;
        break;
      }
    }
    if (ok && getComputedStyle(el).visibility === 'hidden') ok = false;
    if (ok) {
      const r = el.getBoundingClientRect();
      if (r.width < 1 || r.height < 1) ok = false;
    }
    if (ok) out.push(paths[i]);
  });
  return out;
}

// Pure: what changed between two readings. Exported for tests; also used by the collector.
function summarize({ viewport, scrollHeight, properties, all, atLoad, atEnd, shown }) {
  const changed = [];
  all.forEach(([path, tag, cls], i) => {
    const diff = {};
    properties.forEach((p, j) => {
      if (atLoad[i][j] !== atEnd[i][j]) diff[p] = [atLoad[i][j], atEnd[i][j]];
    });
    if (Object.keys(diff).length) changed.push([path, tag, cls, diff]);
  });
  return {
    version: 3,
    viewport,
    scroll_height: scrollHeight,
    elements: all.length,
    changed,
    shown: shown || [],
  };
}

const MAX_FLIPS = 16;
// The trace compares values as rendered: an identity transform is no transform (a script that
// writes `scale(1)` or `translate3d(0, 0, 0)` once has not changed what is shown).
const IDENTITY = new Set(['matrix(1, 0, 0, 1, 0, 0)', 'matrix3d(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)', '0px', '0px 0px', '0px 0px 0px', '1', '1 1', '1 1 1', '0deg']);
function restValue(property, value) {
  return ['transform', 'translate', 'scale', 'rotate'].includes(property) && IDENTITY.has(value) ? 'none' : value;
}
const MAX_TOKENS = 32;
const MAX_VALUE = 256;

// In the page: record what changes while collect-scrolled-state.mjs drives the ramp. `leg(name)`
// names the phase that mutations are attributed to, `step(leg)` names it too and samples every
// element (after each wheel step and after each settle); `raw()` returns what `traceEntries` needs. Elements are those of `elementPaths`; nodes added later are counted.
function traceRecorder(all, paths, properties) {
  const index = new Map(all.map((el, i) => [el, i]));
  const sig = (el) => {
    const cs = getComputedStyle(el);
    return properties.map((p) => restValue(p, cs.getPropertyValue(p))).join('\u0001');
  };
  const inlineMap = (el) => {
    const out = {};
    const s = el.style;
    for (let i = 0; s && i < s.length && i < MAX_TOKENS; i++) out[s[i]] = s.getPropertyValue(s[i]).slice(0, MAX_VALUE);
    return out;
  };
  const tokens = (el) => new Set((el.getAttribute('class') || '').split(/\s+/).filter(Boolean));
  const load = all.map(sig);
  const inlineLoad = all.map(inlineMap);
  const on = all.map(() => false);
  const flips = all.map(() => []);
  const flipsDropped = all.map(() => 0);
  const classTokens = all.map(tokens);
  const classes = all.map(() => new Map());
  const attributes = all.map(() => new Map());
  const writers = all.map(() => new Set());
  const dom = { added: 0, removed: 0, detached: 0 };
  let leg = 'load';
  const y = () => Math.round(scrollY);
  new MutationObserver((records) => {
    for (const m of records) {
      if (m.type === 'childList') {
        dom.added += m.addedNodes.length;
        dom.removed += m.removedNodes.length;
        continue;
      }
      const i = index.get(m.target);
      if (i === undefined) continue;
      if (m.attributeName === 'style') {
        writers[i].add('inline');
      } else if (m.attributeName === 'class') {
        const now = tokens(m.target);
        for (const t of now) if (!classTokens[i].has(t) && !classes[i].has('+' + t)) classes[i].set('+' + t, [t, '+', y(), leg]);
        for (const t of classTokens[i]) if (!now.has(t) && !classes[i].has('-' + t)) classes[i].set('-' + t, [t, '-', y(), leg]);
        classTokens[i] = now;
      } else if (!attributes[i].has(m.attributeName)) {
        attributes[i].set(m.attributeName, [m.attributeName, y(), leg]);
      }
    }
  }).observe(document.body, { subtree: true, childList: true, attributes: true });
  // CSS animations and transitions announce themselves; script Animations are seen by sampling.
  const event = (prefix, name) => (e) => {
    const i = index.get(e.target);
    if (i !== undefined && !e.pseudoElement) writers[i].add(`${prefix}:${e[name]}`);
  };
  document.addEventListener('animationstart', event('animation', 'animationName'), true);
  document.addEventListener('transitionrun', event('transition', 'propertyName'), true);
  // A change is attributed to the position at the start of the step, then two animation frames
  // pass: IntersectionObserver callbacks and scroll handlers have run for that position and a
  // transition they started has a first frame (a smooth scroller may move on meanwhile).
  const frames = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  // How exact the first offsets are, from the positions the page reports: a change seen at a
  // step's sample was triggered between the start of the step before and this sample, so
  // `resolution` (the widest such span on the way down) bounds the error of `first`; `drift`
  // (the most the page moved between a step's start and its sample) is 0 under native wheel
  // scrolling and positive under a smooth scroller, whose offsets then depend on frame timing.
  const motion = { resolution: 0, drift: 0 };
  let previous = 0;
  const step = async (name) => {
    leg = name;
    const at = y();
    await frames();
    const sampled = y();
    if (name === 'down') motion.resolution = Math.max(motion.resolution, sampled - previous);
    motion.drift = Math.max(motion.drift, Math.abs(sampled - at));
    previous = at;
    all.forEach((el, i) => {
      if (!el.isConnected) return;
      const now = sig(el) !== load[i];
      if (now !== on[i]) {
        on[i] = now;
        if (flips[i].length < MAX_FLIPS) flips[i].push([at, name, now]);
        else flipsDropped[i] += 1;
      }
      if (now) {
        for (const a of el.getAnimations ? el.getAnimations() : []) {
          if (a.effect && a.effect.target === el && !a.effect.pseudoElement && !('animationName' in a) && !('transitionProperty' in a)) writers[i].add('waapi');
        }
      }
    });
    return [y(), document.documentElement.scrollHeight, innerHeight];
  };
  const snapshot = () => all.map((el) => (el.isConnected ? sig(el) : null));
  const raw = (end, top) => {
    dom.detached = all.filter((el) => !el.isConnected).length;
    return {
      paths,
      tags: all.map((el) => el.localName.toLowerCase()),
      parents: all.map((el) => (index.has(el.parentElement) ? index.get(el.parentElement) : -1)),
      load,
      end,
      top,
      flips,
      flipsDropped,
      classes: classes.map((m) => [...m.values()].slice(0, MAX_TOKENS)),
      attributes: attributes.map((m) => [...m.values()].slice(0, MAX_TOKENS)),
      inlineLoad,
      inlineEnd: all.map(inlineMap),
      writers: writers.map((s) => [...s].sort()),
      dom,
      motion,
    };
  };
  return { leg: (name) => (leg = name), step, snapshot, raw };
}

// Pure: the trace entries from a recorder's raw output, `end` and `top` being `snapshot()` at the
// bottom and back at the top (null for an element no longer in the document), and `owners`: the
// tag and toggles of each owner that has no entry of its own. A toggle owns an element's change
// only when it happened within `near` px of scroll (collect-scrolled-state.mjs: two wheel steps)
// of the element's first change: a wrapper whose aria-* or data-state changed elsewhere in the
// scroll does not own what changes below it.
function traceEntries(r, near = 160) {
  const n = r.paths.length;
  const differs = (snap, i) => snap[i] !== null && snap[i] !== r.load[i];
  // [index, via] of the nearest element at or above `i` with a toggle near `at`.
  const owner = (i, at) => {
    const close = (y) => Math.abs(y - at) <= near;
    for (let j = i; j >= 0; j = r.parents[j]) {
      const byClass = r.classes[j].some((c) => close(c[2]));
      if (byClass || r.attributes[j].some((a) => close(a[1]))) return [j, r.tags[j].includes('-') ? 'custom-element' : byClass ? 'class' : 'attribute'];
    }
    return r.writers[i].includes('inline') ? [i, 'inline'] : null;
  };
  const entries = [];
  const owners = {};
  for (let i = 0; i < n; i++) {
    if (!r.flips[i].length) continue;
    const firstOn = r.flips[i].find(([, leg, on]) => on && (leg === 'down' || leg === 'end'));
    const atEnd = differs(r.end, i);
    const inline = {};
    const keys = new Set([...Object.keys(r.inlineLoad[i]), ...Object.keys(r.inlineEnd[i])]);
    for (const k of keys) {
      const a = r.inlineLoad[i][k] ?? '';
      const b = r.inlineEnd[i][k] ?? '';
      if (a !== b) inline[k] = [a, b];
    }
    const by = owner(i, r.flips[i][0][0]);
    const entry = {
      path: r.paths[i],
      first: firstOn ? firstOn[0] : null,
      kind: r.flips[i].some(([, leg]) => leg === 'load') ? 'animated' : atEnd ? (differs(r.top, i) ? 'once' : 'reversible') : 'transient',
      flips: r.flips[i],
      classes: r.classes[i],
      attributes: r.attributes[i],
      inline,
      writers: r.writers[i],
      owner: by && [r.paths[by[0]], by[1]],
    };
    if (r.flipsDropped[i]) entry.flipsDropped = r.flipsDropped[i];
    entries.push(entry);
    if (by && !r.flips[by[0]].length) owners[r.paths[by[0]]] = { tag: r.tags[by[0]], classes: r.classes[by[0]], attributes: r.attributes[by[0]] };
  }
  return { entries, owners };
}

// Pure: the budget of one leg of the ramp over `distance` px (collect-scrolled-state.mjs): twice
// the wheel steps the distance needs, plus 60, and a time cap of 4 s per budgeted step unless
// `legMs` is given (only a guard against a page that stops answering, not a pace). Derived from
// the distance, not fixed, so a long page is not cut short.
function legBudget(distance, wheel, legMs = null) {
  const steps = Math.ceil(distance / wheel) * 2 + 60;
  return { steps, ms: legMs ?? steps * 4000 };
}

if (typeof module !== 'undefined') module.exports = { summarize, elementPaths, visibleAtEnd, collectScrolledState, traceRecorder, traceEntries, restValue, legBudget };
