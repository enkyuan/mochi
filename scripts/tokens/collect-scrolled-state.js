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

if (typeof module !== 'undefined') module.exports = { summarize, elementPaths, visibleAtEnd, collectScrolledState };
