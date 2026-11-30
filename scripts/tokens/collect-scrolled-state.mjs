#!/usr/bin/env bun
// Measure the scrolled states of a page in headless Chromium: the load state, a wheel ramp down to
// the bottom and back up to the top sampled at every step (see collect-scrolled-state.js for the
// format), and write `reconstruction/scrolled/<page file>.json`.
//
//   bun scripts/tokens/collect-scrolled-state.mjs --capture <dir> --origin live|<serve url>
//   bun scripts/tokens/collect-scrolled-state.mjs <url> --viewport 1440x900 --out <file>
//
// With --capture, every page and viewport of the capture manifest is measured (the URL list comes
// only from the manifest, so robots.txt and the crawl plan stay decided by `mochi clone`):
//   --origin live         the pages at their captured URLs, right after the clone; only the
//                         origins the capture saw (its pages and external_hosts) may load. This is
//                         the authoritative source: reconstruction/scrolled/<page file>.json.
//   --origin <serve url>  a loopback `mochi serve <capture>` (replay; only that origin may load),
//                         written beside the live files to reconstruction/scrolled/replay/, never
//                         over them; readers prefer the live file.
// Every file records `source` {kind: live|replay, origin, captureManifestSha256, snapshotSha256,
// captureBrowser, collectedAt, gapSeconds}, the parity driver's `env` and `envKey`, and
// `completeness` {reachedScrollY, scrollHeight, steps, truncated, legs}. Without --capture the
// file is not tied to a capture (no hashes; kind replay for a loopback URL, else unknown), and
// `mochi check-evidence` and the style reader refuse it inside one.
//
// The scroll is refused, and nothing is written for that page and viewport, when a leg does not
// reach its end: its distance (scrollHeight - innerHeight) is over --max-leg-px, it takes more
// than twice the wheel steps the distance needs (plus 60), it stops moving for 60 steps (a smooth
// scroller that ignores the wheel), it runs past its time cap (--leg-ms, else 4 s per step of
// that step budget: only a guard against a page that stops answering, not a pace; a large page
// took 1.5 to 3 s per step on a loaded machine; `legBudget` in collect-scrolled-state.js), or the
// page grew while it settled at the bottom; or when the file would be over 8 MiB. The script
// then exits 1 and names what was refused; the budget is re-derived from scrollHeight at each
// step, so a page that grows on the way gets more.
//
// The page is scrolled with real wheel events in small steps (smooth scrollers and scroll-driven
// reveal scripts ignore programmatic `scrollTo` jumps, and a background or hidden browser tab
// does not run them at all, which is why this drives its own headless browser). Bun only:
// playwright-core and Chromium are found, launched and fenced by the parity driver
// (benchmarks/src/parity/driver.ts: MOCHI_PLAYWRIGHT, else benchmarks/node_modules; MOCHI_CHROME,
// else the headless shell the pinned playwright-core installs).
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { environment, guardOrigins, launch, loadPlaywright, scrollTo } from '../../benchmarks/src/parity/driver.ts';

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { legBudget, summarize, traceEntries } = require('./collect-scrolled-state.js');
const COLLECTOR = readFileSync(join(here, 'collect-scrolled-state.js'), 'utf8');
const MAX_FILE_BYTES = 8 * 1024 * 1024;

function argValue(name, fallback) {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : fallback;
}
const capture = argValue('--capture', '');
const url = process.argv[2];
if (!capture && (!url || url.startsWith('--'))) {
  console.error(
    'usage: collect-scrolled-state.mjs --capture <dir> --origin live|<serve url> | <url> [--viewport 1440x900] [--out file]\n' +
      '       [--wheel 80] [--frame-ms 40] [--load-ms 6000] [--settle-ms 3000] [--max-leg-px 250000] [--leg-ms <ms>]',
  );
  process.exit(2);
}
const budget = {
  wheel: Number(argValue('--wheel', '80')),
  frameMs: Number(argValue('--frame-ms', '40')),
  loadMs: Number(argValue('--load-ms', '6000')),
  settleMs: Number(argValue('--settle-ms', '3000')),
  maxLegPx: Number(argValue('--max-leg-px', '250000')),
  legMs: argValue('--leg-ms', '') ? Number(argValue('--leg-ms', '')) : null,
};
// A NaN, zero or negative wheel step, frame, distance cap or time cap would turn the step budget
// or the time cap off (or scroll the wrong way); the load and settle waits may be 0.
for (const [key, flag, zero] of [['wheel', '--wheel'], ['frameMs', '--frame-ms'], ['loadMs', '--load-ms', true], ['settleMs', '--settle-ms', true], ['maxLegPx', '--max-leg-px'], ['legMs', '--leg-ms']]) {
  const v = budget[key];
  if (v !== null && !(Number.isFinite(v) && (v > 0 || (zero && v === 0)))) {
    console.error(`collect-scrolled-state: ${flag} must be a ${zero ? 'non-negative' : 'positive'} number, not ${argValue(flag, '')}`);
    process.exit(2);
  }
}

const properties = ['opacity', 'visibility', 'display', 'transform', 'translate', 'scale', 'rotate', 'clip-path'];

// Runs in the page, after collect-scrolled-state.js is loaded into it: name every element below
// <body> by its child path (`elementPaths`), read the properties and start the trace.
const install = (props) => {
  const { all, paths, names } = elementPaths(document.body);
  window.__scrolledState = {
    shown: () => visibleAtEnd(all, paths),
    names,
    read: () =>
      all.map((el) => {
        const cs = getComputedStyle(el);
        return props.map((p) => cs.getPropertyValue(p));
      }),
    trace: traceRecorder(all, paths, props),
  };
  return all.length;
};

/** One leg of the ramp; `dir` 1 is down, -1 up. Returns whether it reached its end and, if not, why. */
async function ramp(page, dir, leg) {
  const started = Date.now();
  let [y, h, vh] = await page.evaluate(() => [Math.round(scrollY), document.documentElement.scrollHeight, innerHeight]);
  let steps = 0;
  let still = 0;
  let maxY = y;
  for (;;) {
    const distance = Math.max(0, h - vh);
    if (distance > budget.maxLegPx) return { leg, steps, ms: Date.now() - started, maxY, reached: false, reason: `scroll distance ${distance}px is over the ${budget.maxLegPx}px cap` };
    if (dir > 0 ? y + vh >= h - 2 : y <= 1) return { leg, steps, ms: Date.now() - started, maxY, reached: true };
    const { steps: stepBudget, ms: capMs } = legBudget(distance, budget.wheel, budget.legMs);
    if (steps >= stepBudget) return { leg, steps, ms: Date.now() - started, maxY, reached: false, reason: `${steps} wheel steps did not reach the ${dir > 0 ? 'bottom' : 'top'} (budget ${stepBudget} steps and ${capMs} ms for ${distance}px)` };
    if (Date.now() - started > capMs) return { leg, steps, ms: Date.now() - started, maxY, reached: false, reason: `the ${leg} leg ran past its ${capMs} ms cap at scrollY ${y}` };
    await page.mouse.wheel(0, dir * budget.wheel);
    await page.waitForTimeout(budget.frameMs);
    const before = y;
    [y, h, vh] = await page.evaluate((name) => window.__scrolledState.trace.step(name), leg);
    steps += 1;
    maxY = Math.max(maxY, y);
    still = y === before ? still + 1 : 0;
    if (still >= 60) return { leg, steps, ms: Date.now() - started, maxY, reached: false, reason: `the page stopped scrolling at scrollY ${y} for 60 wheel steps` };
  }
}

/** Measure one page at one viewport. Returns `{ result }` or `{ refused }`; never throws for a short scroll. */
async function collectOne(browser, { target, width, height, colorScheme, allowedOrigins }) {
  const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: 1, colorScheme });
  try {
    const page = await context.newPage();
    const blocked = new Set();
    if (allowedOrigins) await guardOrigins(page, allowedOrigins, blocked);
    await page.goto(target, { waitUntil: 'load' });
    await page.waitForTimeout(budget.loadMs);
    await scrollTo(page, 0);
    await page.waitForTimeout(800);
    // Evaluated, not added as a <script> tag: a page's Content-Security-Policy does not apply.
    await page.evaluate(COLLECTOR);
    const count = await page.evaluate(install, properties);
    const atLoad = await page.evaluate(() => window.__scrolledState.read());
    // A second sample before any scroll: what changes now is animated by time, not by the scroll.
    await page.waitForTimeout(1000);
    await page.evaluate(() => window.__scrolledState.trace.step('load'));
    await page.mouse.move(width / 2, height / 2);
    const down = await ramp(page, 1, 'down');
    await page.evaluate(() => window.__scrolledState.trace.leg('end'));
    await page.waitForTimeout(budget.settleMs);
    const [endY, scrollHeight] = await page.evaluate(() => window.__scrolledState.trace.step('end'));
    // A page that grew while it settled at the bottom was not measured at its bottom.
    down.maxY = Math.max(down.maxY, endY);
    if (down.reached && down.maxY + height < scrollHeight - 2) Object.assign(down, { reached: false, reason: `the page grew to ${scrollHeight}px after the bottom was reached at scrollY ${down.maxY}` });
    const atEnd = await page.evaluate(() => window.__scrolledState.read());
    const endSnap = await page.evaluate(() => window.__scrolledState.trace.snapshot());
    const shown = await page.evaluate(() => window.__scrolledState.shown());
    const names = await page.evaluate(() => window.__scrolledState.names);
    const up = down.reached ? await ramp(page, -1, 'up') : { leg: 'up', steps: 0, ms: 0, reached: false, reason: 'not run: the down leg did not reach the bottom' };
    await page.evaluate(() => window.__scrolledState.trace.leg('top'));
    await page.waitForTimeout(budget.settleMs);
    await page.evaluate(() => window.__scrolledState.trace.step('top'));
    const topSnap = await page.evaluate(() => window.__scrolledState.trace.snapshot());
    const raw = await page.evaluate(([e, t]) => window.__scrolledState.trace.raw(e, t), [endSnap, topSnap]);
    const legs = Object.fromEntries([down, up].map(({ leg, ...rest }) => [leg, rest]));
    const completeness = { reachedScrollY: down.maxY, scrollHeight, steps: down.steps + up.steps, truncated: !(down.reached && up.reached), legs };
    if (completeness.truncated) {
      const legsRun = [down, up].map((l) => `${l.leg} ${l.steps} steps in ${l.ms} ms`).join(', ');
      return { refused: `${[down, up].filter((l) => !l.reached).map((l) => `${l.leg}: ${l.reason}`).join('; ')} (${legsRun})`, completeness };
    }
    const result = summarize({ viewport: `${width}x${height}`, scrollHeight, properties, all: names, atLoad, atEnd, shown });
    result.trace = { wheel: budget.wheel, frameMs: budget.frameMs, ...raw.motion, dom: raw.dom, ...traceEntries(raw, 2 * budget.wheel) };
    result.completeness = completeness;
    if (blocked.size) result.blocked = [...blocked].sort();
    return { result, count };
  } finally {
    await context.close();
  }
}

/** Write atomically; refuse a file over the byte cap (`mochi check-evidence` rejects it too). */
function writeResult(file, result) {
  const text = JSON.stringify(result);
  if (Buffer.byteLength(text) > MAX_FILE_BYTES) return `the file would be ${Buffer.byteLength(text)} bytes, over the ${MAX_FILE_BYTES} byte cap`;
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(`${file}.tmp`, text);
  renameSync(`${file}.tmp`, file);
  return null;
}

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
// `mochi serve` on this machine: the rule `mochi check-evidence` applies to a replay file's origin.
const loopback = (u) => u.protocol === 'http:' && ['127.0.0.1', 'localhost', '[::1]'].includes(u.hostname);

// Capture mode: everything that can be refused is checked before a browser starts.
function capturePlan() {
  const origin = argValue('--origin', '');
  if (!origin) throw new Error('--capture needs --origin live or --origin <mochi serve url>');
  const kind = origin === 'live' ? 'live' : 'replay';
  const replay = kind === 'replay' ? new URL(origin) : null;
  if (replay && !loopback(replay)) throw new Error(`a replay origin must be loopback (mochi serve), not ${replay.origin}`);
  const manifestBytes = readFileSync(join(capture, 'manifest.json'));
  const manifest = JSON.parse(manifestBytes);
  const pages = (manifest.pages || []).flatMap((p) => (p.source_evidence || []).map((file) => ({ page: p, file })));
  if (!pages.length) throw new Error(`${capture}/manifest.json lists no source evidence (clone with --source-evidence)`);
  const live = new Set([new URL(manifest.source).origin]);
  for (const p of manifest.pages) for (const u of [p.url, p.final_url]) if (u) live.add(new URL(u).origin);
  for (const host of manifest.external_hosts || []) if (host) for (const scheme of ['https', 'http']) live.add(`${scheme}://${host}`);
  return { kind, replay, manifestBytes, manifest, pages, allowedOrigins: replay ? [replay.origin] : [...live] };
}
let plan;
try {
  plan = capture ? capturePlan() : null;
} catch (e) {
  console.error(`collect-scrolled-state: ${e.message}`);
  process.exit(2);
}

const pw = loadPlaywright();
const browser = await launch(pw);
const refused = [];
try {
  const { env, envKey } = await environment(browser);
  if (plan) {
    const { kind, replay, manifestBytes, manifest, pages, allowedOrigins } = plan;
    for (const { page, file } of pages) {
      const snapshotBytes = readFileSync(join(capture, file));
      const snapshot = JSON.parse(snapshotBytes);
      const captured = new URL(snapshot.url || page.final_url || page.url);
      const target = replay ? `${replay.origin}${captured.pathname}${captured.search}` : captured.href;
      const { width, height } = snapshot.viewport;
      const name = basename(file);
      const out = join(capture, 'reconstruction', 'scrolled', ...(replay ? ['replay'] : []), name);
      const collectedAt = new Date();
      const r = await collectOne(browser, { target, width, height, colorScheme: snapshot.color_scheme === 'light' ? 'light' : 'dark', allowedOrigins });
      if (r.refused) {
        refused.push(`${name}: ${r.refused}`);
        console.error(`${name}: refused, nothing written (${r.refused})`);
        continue;
      }
      r.result.source = {
        kind,
        origin: replay ? replay.origin : captured.origin,
        captureManifestSha256: sha256(manifestBytes),
        snapshotSha256: sha256(snapshotBytes),
        captureBrowser: manifest.browser ?? null,
        collectedAt: collectedAt.toISOString(),
        gapSeconds: typeof manifest.capturedAt === 'number' ? Math.round((collectedAt.getTime() - manifest.capturedAt) / 1000) : null,
      };
      r.result.env = env;
      r.result.envKey = envKey;
      const tooBig = writeResult(out, r.result);
      if (tooBig) {
        refused.push(`${name}: ${tooBig}`);
        console.error(`${name}: refused, nothing written (${tooBig})`);
        continue;
      }
      const e = r.result.trace.entries;
      console.log(
        `${name} (${kind}): ${r.count} elements, ${r.result.changed.length} changed at the bottom, ${r.result.shown.length} shown, ` +
          `trace ${e.length} (${['once', 'reversible', 'transient', 'animated'].map((k) => `${e.filter((x) => x.kind === k).length} ${k}`).join(', ')}), ` +
          `${r.result.completeness.steps} steps -> ${out}`,
      );
    }
  } else {
    const [width, height] = argValue('--viewport', '1440x900').split('x').map(Number);
    const out = argValue('--out', '');
    const collectedAt = new Date();
    const r = await collectOne(browser, { target: url, width, height, colorScheme: 'dark', allowedOrigins: null });
    if (r.refused) refused.push(`${url} ${width}x${height}: ${r.refused}`);
    else {
      // Not tied to a capture, so not evidence: a loopback URL is a replay, any other an unknown
      // origin (whether it is a capture's live site is only known with --capture). Without the
      // capture manifest and snapshot hashes, mochi check-evidence refuses the file in a capture.
      const target = new URL(url);
      r.result.source = { kind: loopback(target) ? 'replay' : 'unknown', origin: target.origin, captureManifestSha256: null, snapshotSha256: null, captureBrowser: null, collectedAt: collectedAt.toISOString(), gapSeconds: null };
      r.result.env = env;
      r.result.envKey = envKey;
      const tooBig = out ? writeResult(out, r.result) : null;
      if (tooBig) refused.push(`${url} ${width}x${height}: ${tooBig}`);
      else
        console.log(
          `${r.result.viewport}: ${r.count} elements, scroll height ${r.result.scroll_height}, ${r.result.changed.length} changed, ` +
            `${r.result.shown.length} shown at the end, trace ${r.result.trace.entries.length}` +
            (out ? ` -> ${out}` : ''),
        );
    }
  }
} finally {
  await browser.close();
}
if (refused.length) {
  console.error(`refused ${refused.length} (nothing written for them):\n  ${refused.join('\n  ')}`);
  process.exit(1);
}
