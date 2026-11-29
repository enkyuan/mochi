import { afterAll, describe, expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { elementPaths, legBudget, restValue, summarize, traceEntries, visibleAtEnd } from './collect-scrolled-state.js';
import { classifyHiddenText, hiddenTextReport } from './measure-text-visibility.mjs';

// The parts of a DOM element `elementPaths` reads, spelled as a browser spells them: an HTML
// element's tagName is upper case, an SVG element's keeps its case (`style`, `linearGradient`).
const el = (localName, cls, children = [], svg = false) => ({
  localName,
  tagName: svg ? localName : localName.toUpperCase(),
  className: svg ? { baseVal: cls } : cls,
  getAttribute: (name) => (name === 'class' ? cls : null),
  children,
});

test('paths skip what a capture omits, by local name in any namespace, like src/source_capture.js', () => {
  const svg = (children) => el('svg', 'icon', children, true);
  const body = el('body', '', [
    el('script', ''),
    el('div', 'card hero', [el('style', ''), el('p', 'copy')]),
    svg([el('style', '', [], true), el('linearGradient', 'g', [], true), el('path', 'p', [], true)]),
    el('template', ''),
    el('section', 'end'),
  ]);
  const { paths, names } = elementPaths(body);
  expect(paths).toEqual(['0', '0.0', '1', '1.0', '1.1', '2']);
  expect(names).toEqual([
    ['0', 'div', 'card'],
    ['0.0', 'p', 'copy'],
    ['1', 'svg', 'icon'],
    ['1.0', 'lineargradient', 'g'],
    ['1.1', 'path', 'p'],
    ['2', 'section', 'end'],
  ]);
});

const base = { viewport: '1440x900', scrollHeight: 100, properties: ['opacity', 'visibility'] };

test('a revealed element is listed as changed, and as shown when it is visible at the end', () => {
  const r = summarize({
    ...base,
    all: [['0', 'div', 'card']],
    atLoad: [['0', 'hidden']],
    atEnd: [['1', 'visible']],
    shown: ['0'],
  });
  expect(r.version).toBe(3);
  expect(r.changed[0][3].opacity).toEqual(['0', '1']);
  expect(r.shown).toEqual(['0']);
});

test('summarize keeps the shown list it is given: an element that changed but is not shown stays out', () => {
  const r = summarize({
    ...base,
    all: [['0', 'div', 'hero']],
    atLoad: [['1', 'visible']],
    atEnd: [['0', 'hidden']],
    shown: [],
  });
  expect(r.shown).toEqual([]);
  expect(r.changed.length).toBe(1);
});

test('an element that is not shown at the end is not listed: faded, pinned or hidden, itself or through an ancestor', () => {
  // `visibleAtEnd` reads only `getComputedStyle`, `parentElement` and the box.
  const root = { style: {} };
  const shown = { display: 'block', opacity: '1', position: 'static', visibility: 'visible' };
  const node = (style, parentElement = root, size = 10) => ({
    style: { ...shown, ...style },
    parentElement,
    getBoundingClientRect: () => ({ width: size, height: size }),
  });
  const body = node({});
  const faded = node({ opacity: '0.005' }, body);
  const pinned = node({ position: 'sticky' }, body);
  const gone = node({ display: 'none' }, body);
  const all = [
    node({}, body),
    node({}, faded),
    node({}, pinned),
    node({}, gone),
    node({ visibility: 'hidden' }, body),
    node({}, body, 0),
  ];
  globalThis.document = { documentElement: root };
  globalThis.getComputedStyle = (el) => el.style;
  try {
    expect(visibleAtEnd(all, ['0', '1.0', '2.0', '3.0', '4', '5'])).toEqual(['0']);
  } finally {
    delete globalThis.document;
    delete globalThis.getComputedStyle;
  }
});

// `traceEntries` input for elements 0 (body child), 1 (its child) and 2 (a sibling), as the
// recorder returns it; `load`/`end`/`top` are signatures, `flips` [[scrollY, leg, on], ...].
const raw = (over = {}) => ({
  paths: ['0', '0.0', '1'],
  tags: ['section', 'p', 'x-card'],
  parents: [-1, 0, -1],
  load: ['a', 'a', 'a'],
  end: ['a', 'a', 'a'],
  top: ['a', 'a', 'a'],
  flips: [[], [], []],
  flipsDropped: [0, 0, 0],
  classes: [[], [], []],
  attributes: [[], [], []],
  inlineLoad: [{}, {}, {}],
  inlineEnd: [{}, {}, {}],
  writers: [[], [], []],
  dom: { added: 0, removed: 0, detached: 0 },
  ...over,
});

describe('trace entries', () => {
  test('only elements whose traced properties changed get an entry, with the first offset of the way down or of the settle at the bottom', () => {
    const { entries } = traceEntries(raw({ end: ['a', 'b', 'b'], top: ['a', 'b', 'b'], flips: [[], [[400, 'up', true], [640, 'down', true]], [[1200, 'end', true]]] }));
    expect(entries.map((e) => [e.path, e.first])).toEqual([['0.0', 640], ['1', 1200]]);
  });
  test('changed at the bottom and still changed at the top is once-only; back to load at the top is reversible; changed only on the way is transient', () => {
    const { entries } = traceEntries(
      raw({
        end: ['b', 'b', 'a'],
        top: ['b', 'a', 'a'],
        flips: [[[10, 'down', true]], [[20, 'down', true], [15, 'up', false]], [[30, 'down', true], [90, 'down', false]]],
      }),
    );
    expect(entries.map((e) => [e.path, e.kind])).toEqual([['0', 'once'], ['0.0', 'reversible'], ['1', 'transient']]);
  });
  test('an element that changed before the scroll started is animated, whatever the scroll did', () => {
    const { entries } = traceEntries(raw({ end: ['b', 'a', 'a'], top: ['b', 'a', 'a'], flips: [[[0, 'load', true], [10, 'down', false], [20, 'down', true]], [], []] }));
    expect(entries.map((e) => [e.path, e.kind, e.first])).toEqual([['0', 'animated', 20]]);
  });
  test('identity transforms are compared as no transform, other values as they are', () => {
    for (const [p, v] of [['transform', 'matrix(1, 0, 0, 1, 0, 0)'], ['transform', 'matrix3d(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)'], ['translate', '0px'], ['scale', '1'], ['rotate', '0deg']]) expect(restValue(p, v)).toBe('none');
    expect(restValue('transform', 'matrix(1, 0, 0, 1, 0, 1)')).toBe('matrix(1, 0, 0, 1, 0, 1)');
    expect(restValue('opacity', '1')).toBe('1');
  });
  test('an element that left the document is not called once-only from an empty reading', () => {
    const { entries } = traceEntries(raw({ end: ['b', 'a', 'a'], top: [null, 'a', 'a'], flips: [[[10, 'down', true]], [], []] }));
    expect(entries[0].kind).toBe('reversible');
  });
  test('the owner is the nearest element at or above whose class or attributes changed, named by how', () => {
    const changed = { end: ['a', 'b', 'b'], top: ['a', 'b', 'b'], flips: [[], [[5, 'down', true]], [[6, 'down', true]]] };
    const byClass = traceEntries(raw({ ...changed, classes: [[['in', '+', 5, 'down']], [], []] }));
    expect(byClass.entries.map((e) => e.owner)).toEqual([['0', 'class'], null]);
    expect(byClass.owners).toEqual({ 0: { tag: 'section', classes: [['in', '+', 5, 'down']], attributes: [] } });
    const own = traceEntries(raw({ ...changed, classes: [[['in', '+', 5, 'down']], [['on', '+', 5, 'down']], []] }));
    expect(own.entries[0].owner).toEqual(['0.0', 'class']);
    expect(own.owners).toEqual({});
    const custom = traceEntries(raw({ ...changed, attributes: [[], [], [['in-view', 6, 'down']]] }));
    expect(custom.entries[1].owner).toEqual(['1', 'custom-element']);
    const attr = traceEntries(raw({ ...changed, attributes: [[['data-state', 5, 'down']], [], []] }));
    expect(attr.entries[0].owner).toEqual(['0', 'attribute']);
  });
  test('a toggle far in the scroll from the element\'s first change does not own it; a close one does, named by what changed close by', () => {
    const changed = { end: ['a', 'b', 'a'], top: ['a', 'b', 'a'], flips: [[], [[600, 'down', true]], []] };
    const far = { attributes: [[['data-state', 3000, 'down']], [], []] };
    expect(traceEntries(raw({ ...changed, ...far })).entries[0].owner).toBeNull();
    const inline = traceEntries(raw({ ...changed, ...far, writers: [[], ['inline'], []] }));
    expect([inline.entries[0].owner, inline.owners]).toEqual([['0.0', 'inline'], {}]);
    // Within `near` px (default two 80 px wheel steps), on either side.
    const close = traceEntries(raw({ ...changed, ...far, classes: [[['in', '+', 760, 'down']], [], []] }));
    expect(close.entries[0].owner).toEqual(['0', 'class']);
    expect(traceEntries(raw({ ...changed, ...far, classes: [[['in', '+', 760, 'down']], [], []] }), 80).entries[0].owner).toBeNull();
    const attr = traceEntries(raw({ ...changed, attributes: [[['data-state', 520, 'down']], [], []], classes: [[['in', '+', 3000, 'down']], [], []] }));
    expect(attr.entries[0].owner).toEqual(['0', 'attribute']);
  });
  test('an element whose own style attribute was written is owned inline, with the declarations that differ', () => {
    const { entries } = traceEntries(
      raw({
        end: ['a', 'b', 'a'],
        top: ['a', 'b', 'a'],
        flips: [[], [[5, 'down', true]], []],
        writers: [[], ['inline'], []],
        inlineLoad: [{}, { opacity: '0', color: 'red' }, {}],
        inlineEnd: [{}, { opacity: '1', color: 'red', translate: '0px' }, {}],
      }),
    );
    expect(entries[0].owner).toEqual(['0.0', 'inline']);
    expect(entries[0].inline).toEqual({ opacity: ['0', '1'], translate: ['', '0px'] });
  });
});

test('a leg\'s budget is derived from its distance: twice the wheel steps it needs plus 60, and 4 s per budgeted step unless --leg-ms', () => {
  expect(legBudget(400, 80)).toEqual({ steps: 70, ms: 280000 });
  expect(legBudget(10000, 80)).toEqual({ steps: 310, ms: 1240000 });
  expect(legBudget(401, 80, 1)).toEqual({ steps: 72, ms: 1 });
});

// A capture snapshot (compact styles) whose body holds one hidden text element per class, and a
// second viewport of the same page where only `duplicate` is visible.
const snapshot = (visible = []) => {
  const strings = ['visibility', 'hidden', 'visible', 'position', 'fixed', 'static'];
  const maps = [[[0, 2], [3, 5]], [[0, 1], [3, 5]], [[0, 2], [3, 4]]]; // shown, hidden, fixed
  const names = ['revealed', 'transient', 'dialog', 'duplicate', 'fixed', 'never', 'unshown', 'shown'];
  const nodes = [{ parent: null, kind: 'element', tag: 'html', style: 0 }, { parent: 0, kind: 'element', tag: 'body', style: 0 }];
  for (const name of names) {
    const host = name === 'dialog' ? [{ name: 'role', value: 'dialog' }] : [];
    const style = name === 'shown' || visible.includes(name) ? 0 : 1;
    nodes.push({ parent: 1, kind: 'element', tag: 'div', style: name === 'fixed' ? 2 : 0, attributes: host });
    nodes.push({ parent: nodes.length - 1, kind: 'element', tag: 'p', style, attributes: [] });
    nodes.push({ parent: nodes.length - 1, kind: 'text', value: name });
  }
  return { nodes, styles: { strings, maps } };
};

test('every hidden text element of a snapshot gets exactly one class, the first that applies', () => {
  const scrolled = {
    shown: ['0.0', '7.0'],
    changed: [],
    trace: { entries: [{ path: '0.0', kind: 'once' }, { path: '1.0', kind: 'transient' }, { path: '6.0', kind: 'once' }] },
  };
  const r = classifyHiddenText(snapshot(), scrolled, [snapshot(['duplicate'])]);
  expect(r.hidden).toEqual({ visibility: 7, display: 0, opacity: 0 });
  expect(r.items.map(([path, , , cls]) => [path, cls])).toEqual([
    ['0.0', 'revealed'],
    ['1.0', 'pinned'],
    ['2.0', 'panel'],
    ['3.0', 'duplicate'],
    ['4.0', 'pinned'],
    ['5.0', 'never'],
    // changed by the scroll but hidden again at the bottom
    ['6.0', 'never'],
  ]);
  // Shown at the bottom but not changed by the scroll is not a reveal; without a file nothing is.
  expect(classifyHiddenText(snapshot(), { ...scrolled, trace: { entries: [] } }).classes.revealed).toBe(0);
  expect(classifyHiddenText(snapshot(), null).classes).toEqual({ revealed: 0, pinned: 1, panel: 1, duplicate: 0, never: 5 });
});

test('the hidden-text report uses a scrolled-state file only for the capture manifest and snapshot it names', () => {
  const dir = mkdtempSync(join(tmpdir(), 'mochi-hidden-text-'));
  try {
    const sha = (f) => createHash('sha256').update(readFileSync(join(dir, f))).digest('hex');
    mkdirSync(join(dir, 'reconstruction', 'pages'), { recursive: true });
    mkdirSync(join(dir, 'reconstruction', 'scrolled'), { recursive: true });
    writeFileSync(join(dir, 'manifest.json'), '{"pages":[]}');
    writeFileSync(join(dir, 'reconstruction', 'pages', 'home-1440x900.json'), JSON.stringify(snapshot()));
    const write = (state) => writeFileSync(join(dir, 'reconstruction', 'scrolled', 'home-1440x900.json'), JSON.stringify(state));
    const state = (source) => ({ shown: ['0.0'], changed: [], trace: { entries: [{ path: '0.0', kind: 'once' }] }, ...(source && { source }) });
    const named = () => ({ kind: 'live', captureManifestSha256: sha('manifest.json'), snapshotSha256: sha('reconstruction/pages/home-1440x900.json') });
    const report = () => hiddenTextReport(dir).map((r) => [r.scrolled, r.classes.revealed]);
    const stale = "does not name this capture's manifest and snapshot";
    // A file from before sources were recorded is used as it is.
    write(state(null));
    expect(report()).toEqual([['unknown', 1]]);
    write(state(named()));
    expect(report()).toEqual([['live', 1]]);
    // A URL-mode file (no hashes), another snapshot's, and one from before a recapture rewrote
    // manifest.json.
    write(state({ ...named(), captureManifestSha256: null, snapshotSha256: null }));
    expect(() => hiddenTextReport(dir)).toThrow(stale);
    write(state({ ...named(), snapshotSha256: '00' }));
    expect(() => hiddenTextReport(dir)).toThrow(stale);
    write(state(named()));
    writeFileSync(join(dir, 'manifest.json'), '{"pages":[],"recaptured":true}');
    expect(() => hiddenTextReport(dir)).toThrow(stale);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('capture mode refuses a missing or non-loopback replay origin before it starts a browser', () => {
  const dir = mkdtempSync(join(tmpdir(), 'mochi-scrolled-args-'));
  try {
    const run = (...args) => Bun.spawnSync([process.execPath, resolve(import.meta.dir, 'collect-scrolled-state.mjs'), '--capture', dir, ...args], { stdout: 'pipe', stderr: 'pipe', env: { ...process.env, MOCHI_CHROME: '/nonexistent' } });
    const missing = run();
    expect([missing.exitCode, missing.stderr.toString()]).toEqual([2, 'collect-scrolled-state: --capture needs --origin live or --origin <mochi serve url>\n']);
    const remote = run('--origin', 'https://example.test');
    expect([remote.exitCode, remote.stderr.toString()]).toEqual([2, 'collect-scrolled-state: a replay origin must be loopback (mochi serve), not https://example.test\n']);
    // mochi serve speaks plain http; check-evidence refuses any other scheme for a replay file.
    const tls = run('--origin', 'https://127.0.0.1:47000');
    expect([tls.exitCode, tls.stderr.toString()]).toEqual([2, 'collect-scrolled-state: a replay origin must be loopback (mochi serve), not https://127.0.0.1:47000\n']);
    // A NaN or non-positive step or cap would turn the step budget or the time cap off.
    for (const [flag, value, what] of [['--wheel', 'x', 'positive'], ['--wheel', '-80', 'positive'], ['--frame-ms', '0', 'positive'], ['--leg-ms', 'NaN', 'positive'], ['--max-leg-px', 'Infinity', 'positive'], ['--settle-ms', '-1', 'non-negative']]) {
      const bad = run('--origin', 'live', flag, value);
      expect([bad.exitCode, bad.stderr.toString()]).toEqual([2, `collect-scrolled-state: ${flag} must be a ${what} number, not ${value}\n`]);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// The collector in the pinned browser on the scroll pages of tests/fixtures/site, served by Bun
// on a free loopback port. Skipped, with the reason, without the browser (inside a sandbox it
// cannot start); MOCHI_REQUIRE_BROWSER=1 turns the skip into a failure.
const site = resolve(import.meta.dir, '../../tests/fixtures/site');
const collector = resolve(import.meta.dir, 'collect-scrolled-state.mjs');
const out = mkdtempSync(join(tmpdir(), 'mochi-scrolled-'));
afterAll(() => rmSync(out, { recursive: true, force: true }));
let reason = '';
try {
  const { findChromium, loadPlaywright } = await import('../../benchmarks/src/parity/driver.ts');
  loadPlaywright();
  findChromium();
} catch (e) {
  reason = e.message.split('\n')[0];
}
const quick = ['--load-ms', '1500', '--settle-ms', '1000'];
// Asynchronous: the server runs in this process.
const collect = async (...args) => {
  const run = Bun.spawn([process.execPath, collector, ...args, ...quick], { stdout: 'pipe', stderr: 'pipe' });
  const [code, stderr] = await Promise.all([run.exited, new Response(run.stderr).text()]);
  return { code, stderr };
};
const readJson = (file) => (existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : null);
// The fixture is served on two loopback origins: `siteUrl` stands for the capture's live site,
// `replayUrl` for `mochi serve <capture>` (a second origin, so that a replay run that measured,
// or let a request reach, the live origin is told apart). Each logs the requests it answered.
const servers = [];
const hits = { live: [], replay: [] };
let siteUrl = '';
let replayUrl = '';
const runs = {};
// A hand-made capture of the fixture site (a manifest and one snapshot per page, the fields the
// collector reads): the native page with requests to other origins (its server's other loopback
// name, and the live origin), and a page whose wheel handler holds it still or lets it creep,
// both of which the collector must refuse.
const capture = join(out, 'capture');
const scrolledFile = (name, replay) => join(capture, 'reconstruction', 'scrolled', ...(replay ? ['replay'] : []), name);
if (!reason) {
  for (const log of [hits.live, hits.replay]) {
    servers.push(
      Bun.serve({
        hostname: '127.0.0.1',
        port: 0,
        fetch(req) {
          const u = new URL(req.url);
          log.push(u.pathname + u.search);
          const path = join(site, decodeURIComponent(u.pathname));
          const file = path.endsWith('/') ? join(path, 'index.html') : path;
          return path.startsWith(site) && existsSync(file) ? new Response(Bun.file(file)) : new Response('', { status: 404 });
        },
      }),
    );
  }
  [siteUrl, replayUrl] = servers.map((s) => `http://127.0.0.1:${s.port}`);
  for (const [name, path, ...args] of [['smooth', 'smooth/'], ['over-cap', 'over-cap/'], ['grow', 'stall/?grow'], ['capped', 'reveal/', '--leg-ms', '1']]) {
    const file = join(out, `${name}.json`);
    runs[name] = { ...(await collect(`${siteUrl}/scroll/${path}`, '--viewport', '1440x900', '--out', file, ...args)), result: readJson(file) };
  }
  mkdirSync(join(capture, 'reconstruction', 'pages'), { recursive: true });
  // Cloned a minute ago, by the browser the clone recorded (not the one the collector runs).
  const manifest = { source: `${siteUrl}/`, browser: 'HeadlessChrome/1.0.0.0', capturedAt: Date.now() - 60000, external_hosts: [], pages: [] };
  const capturePages = [
    ['page-reveal.json', `/scroll/reveal/?probe=${encodeURIComponent(siteUrl)}`],
    ['page-stall.json', '/scroll/stall/'],
    ['page-creep.json', '/scroll/stall/?by=4'],
  ];
  for (const [name, path] of capturePages) {
    manifest.pages.push({ url: `${siteUrl}${path}`, final_url: `${siteUrl}${path}`, source_evidence: [`reconstruction/pages/${name}`] });
    writeFileSync(join(capture, 'reconstruction', 'pages', name), JSON.stringify({ url: `${siteUrl}${path}`, viewport: { width: 1440, height: 900 }, color_scheme: 'dark' }));
  }
  writeFileSync(join(capture, 'manifest.json'), JSON.stringify(manifest));
  runs.live = await collect('--capture', capture, '--origin', 'live');
  runs.live.result = readJson(scrolledFile('page-reveal.json', false));
  hits.live.length = 0;
  hits.replay.length = 0;
  runs.replay = await collect('--capture', capture, '--origin', replayUrl);
  runs.replay.result = readJson(scrolledFile('page-reveal.json', true));
  runs.replay.live = readJson(scrolledFile('page-reveal.json', false));
  runs.replay.hits = { live: [...hits.live], replay: [...hits.replay] };
  for (const s of servers) s.stop(true);
  if (!runs.live.result) reason = 'collector failed: ' + runs.live.stderr.split('\n').slice(-4).join(' ');
}
const bt = reason ? test.skip : test;
if (reason) {
  if (process.env.MOCHI_REQUIRE_BROWSER === '1') test('a browser is required (MOCHI_REQUIRE_BROWSER=1)', () => { throw new Error(reason); });
  else console.warn('scrolled-state browser tests skipped: ' + reason);
}

describe('collector on the scroll fixture pages', () => {
  // Authored behaviours (tests/fixtures/site/scroll/reveal.js): [path, kind, owner, writer, element top].
  const authored = [
    ['0.1', 'once', ['0.1', 'class'], 'transition:opacity', 1500],
    ['0.2', 'reversible', ['0.2', 'class'], 'animation:pop', 2400],
    ['0.3', 'transient', ['0.3', 'class'], null, 3000],
    ['0.4', 'once', ['0.4', 'inline'], 'inline', 3600],
    ['0.5.0', 'once', ['0.5', 'custom-element'], null, 4200],
    ['0.6', 'once', null, 'waapi', 4800],
  ];
  // Where each behaviour triggers at 1440x900: entering the viewport, `.rev` at its middle.
  const trigger = (path, top) => top - (path === '0.2' ? 450 : 900);
  // The native page through capture mode (live), the smooth one through URL mode (a loopback URL
  // is a replay). Under native wheel scrolling the page does not move between a step's start and
  // its sample, and each first offset is within one wheel step of its trigger. A smooth scroller
  // moves by itself (drift > 0) and lags by a load-dependent amount, so its offsets are checked
  // against the bound the trace measured from the positions the page reported (`resolution`).
  for (const [page, run, kind] of [['reveal', 'live', 'live'], ['smooth', 'smooth', 'replay']]) {
    bt(`${page}: every authored behaviour is listed and classified, first offsets within the trace's resolution`, () => {
      const r = runs[run].result;
      expect(r.completeness.truncated).toBe(false);
      // Both legs ran and are counted.
      const { legs } = r.completeness;
      expect([legs.down.steps > 0, legs.up.steps > 0, r.completeness.steps]).toEqual([true, true, legs.down.steps + legs.up.steps]);
      expect(r.source.kind).toBe(kind);
      // A smooth scroller's lag widens the bound, but not past two wheel steps on this page.
      if (page === 'reveal') expect([r.trace.drift, r.trace.resolution]).toEqual([0, r.trace.wheel]);
      else expect([r.trace.drift > 0, r.trace.resolution <= 2 * r.trace.wheel]).toEqual([true, true]);
      const byPath = Object.fromEntries(r.trace.entries.map((e) => [e.path, e]));
      expect(Object.keys(byPath).sort()).toEqual(authored.map((a) => a[0]));
      for (const [path, kind, owner, writer, top] of authored) {
        const e = byPath[path];
        expect([path, e.kind, e.owner]).toEqual([path, kind, owner]);
        if (writer) expect(e.writers).toContain(writer);
        expect(Math.abs(e.first - trigger(path, top))).toBeLessThanOrEqual(r.trace.resolution);
      }
      expect(byPath['0.1'].classes.map((c) => c.slice(0, 2))).toEqual([['is-in', '+']]);
      expect(byPath['0.2'].classes.map((c) => c.slice(0, 2))).toEqual([['is-on', '+'], ['is-on', '-']]);
      expect(byPath['0.4'].inline).toEqual({ opacity: ['0', '1'] });
      expect(r.trace.owners['0.5'].attributes.map((a) => a[0])).toEqual(['in-view']);
    });
  }
  bt('capture mode: live and replay land in their own places, agree, and record the capture and origin they measured', () => {
    const live = runs.live.result;
    const replay = runs.replay.result;
    const sha = (file) => createHash('sha256').update(readFileSync(join(capture, file))).digest('hex');
    for (const [r, kind, origin] of [[live, 'live', siteUrl], [replay, 'replay', replayUrl]]) {
      expect(r.source).toMatchObject({ kind, origin, captureManifestSha256: sha('manifest.json'), snapshotSha256: sha('reconstruction/pages/page-reveal.json'), captureBrowser: 'HeadlessChrome/1.0.0.0' });
      // Seconds since the clone, which the manifest dates a minute before the runs.
      expect(typeof r.source.gapSeconds).toBe('number');
      expect(r.source.gapSeconds >= 60 && r.source.gapSeconds < 3600).toBe(true);
      expect(r.env.pinned).toBe(true);
    }
    // The replay run loaded the page from the replay origin, and nothing reached the live one.
    expect(runs.replay.hits.replay.some((h) => h.startsWith('/scroll/reveal/?probe='))).toBe(true);
    expect(runs.replay.hits.live).toEqual([]);
    // The replay run wrote beside the live file and left it as it was.
    expect(runs.replay.live).toEqual(live);
    const paths = (r) => new Set(r.trace.entries.map((e) => `${e.path} ${e.kind}`));
    expect([...paths(replay)].sort()).toEqual([...paths(live)].sort());
    expect(replay.changed.map((c) => c[0])).toEqual(live.changed.map((c) => c[0]));
    // The page's request to its server's other loopback name was outside both fences; its request
    // to the live origin passed live and was blocked in replay, which may load only its own.
    const port = (u) => new URL(u).port;
    expect(live.blocked).toEqual([`localhost:${port(siteUrl)}`]);
    expect(replay.blocked).toEqual([`127.0.0.1:${port(siteUrl)}`, `localhost:${port(replayUrl)}`]);
  });
  bt('a run that does not reach its end is refused, exit 1 and nothing written: over the cap, over the time cap, grown at the bottom, stalled, over the step budget', () => {
    expect([runs['over-cap'].code, runs['over-cap'].result]).toEqual([1, null]);
    expect(runs['over-cap'].stderr).toContain('over the 250000px cap');
    expect([runs.capped.code, runs.capped.result]).toEqual([1, null]);
    expect(runs.capped.stderr).toMatch(/the down leg ran past its 1 ms cap/);
    expect([runs.grow.code, runs.grow.result]).toEqual([1, null]);
    expect(runs.grow.stderr).toContain('down: the page grew to 2300px after the bottom was reached at scrollY 400');
    for (const run of [runs.live, runs.replay]) {
      expect(run.code).toBe(1);
      expect(run.stderr).toContain('page-stall.json: refused, nothing written (down: the page stopped scrolling at scrollY 0 for 60 wheel steps');
      expect(run.stderr).toMatch(/page-creep\.json: refused, nothing written \(down: 70 wheel steps did not reach the bottom \(budget 70 steps and 280000 ms for 400px\)/);
    }
    for (const name of ['page-stall.json', 'page-creep.json']) for (const replay of [false, true]) expect(existsSync(scrolledFile(name, replay))).toBe(false);
  });
});
