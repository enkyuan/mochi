#!/usr/bin/env bun
// Measure the scrolled end state of a page in headless Chromium and write
// `reconstruction/scrolled/<page file>.json` (see collect-scrolled-state.js for the format).
//
//   bun scripts/tokens/collect-scrolled-state.mjs <url> --viewport 1440x900 --out <file>
//
// The page is scrolled with real wheel events in small steps (smooth scrollers and scroll-driven
// reveal scripts ignore programmatic `scrollTo` jumps, and a background or hidden browser tab
// does not run them at all, which is why this drives its own headless browser). Needs
// `playwright-core` (MOCHI_PLAYWRIGHT=<node_modules dir>, or benchmarks/node_modules) and a
// Chromium (MOCHI_CHROME, or Playwright's cache).
import { createRequire } from 'node:module';
import { existsSync, readdirSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { summarize } = require('./collect-scrolled-state.js');

function argValue(name, fallback) {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : fallback;
}
const url = process.argv[2];
if (!url || url.startsWith('--')) {
  console.error('usage: collect-scrolled-state.mjs <url> [--viewport 1440x900] [--out file] [--wheel 80] [--frame-ms 40]');
  process.exit(2);
}
const [width, height] = argValue('--viewport', '1440x900').split('x').map(Number);
const out = argValue('--out', '');
const wheel = Number(argValue('--wheel', '80'));
const frameMs = Number(argValue('--frame-ms', '40'));
const loadMs = Number(argValue('--load-ms', '6000'));
const settleMs = Number(argValue('--settle-ms', '3000'));

function loadPlaywright() {
  const dirs = [
    process.env.MOCHI_PLAYWRIGHT,
    resolve(here, '../../benchmarks/node_modules'),
    resolve(process.cwd(), 'node_modules'),
  ].filter(Boolean);
  for (const dir of dirs) {
    try {
      return createRequire(join(dir, 'noop.js'))('playwright-core');
    } catch {}
  }
  throw new Error('playwright-core not found: set MOCHI_PLAYWRIGHT to a node_modules directory containing it');
}

function findChromium() {
  if (process.env.MOCHI_CHROME) return process.env.MOCHI_CHROME;
  for (const root of [join(homedir(), 'Library/Caches/ms-playwright'), join(homedir(), '.cache/ms-playwright')]) {
    if (!existsSync(root)) continue;
    const shells = readdirSync(root).filter((n) => n.startsWith('chromium_headless_shell-')).sort().reverse();
    for (const s of shells) {
      for (const sub of readdirSync(join(root, s))) {
        const exe = join(root, s, sub, 'chrome-headless-shell');
        if (existsSync(exe)) return exe;
      }
    }
  }
  return undefined;
}

const properties = ['opacity', 'visibility', 'display', 'transform', 'translate', 'scale', 'rotate', 'clip-path'];

// Runs in the page: name every element below <body> by its child path (skipping tags a capture
// does not record) and read the properties.
const install = (props) => {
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
  })(document.body, '');
  const firstClass = (el) => {
    const c = typeof el.className === 'string' ? el.className : el.getAttribute('class') || '';
    return c.split(/\s+/).filter(Boolean)[0] || '';
  };
  const shownNow = () =>
    all
      .map((el, i) => {
        for (let e = el; e && e !== document.documentElement; e = e.parentElement) {
          const cs = getComputedStyle(e);
          if (cs.display === 'none' || parseFloat(cs.opacity) < 0.01 || cs.position === 'fixed' || cs.position === 'sticky') return null;
        }
        if (getComputedStyle(el).visibility === 'hidden') return null;
        const r = el.getBoundingClientRect();
        return r.width < 1 || r.height < 1 ? null : paths[i];
      })
      .filter(Boolean);
  window.__scrolledState = {
    shown: shownNow,
    names: all.map((el, i) => [paths[i], el.tagName.toLowerCase(), firstClass(el)]),
    read: () =>
      all.map((el) => {
        const cs = getComputedStyle(el);
        return props.map((p) => cs.getPropertyValue(p));
      }),
  };
  return all.length;
};

const pw = loadPlaywright();
const browser = await pw.chromium.launch({
  executablePath: findChromium(),
  args: ['--no-sandbox', '--use-gl=angle', '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'],
});
try {
  const context = await browser.newContext({ viewport: { width, height }, colorScheme: 'dark' });
  const page = await context.newPage();
  await page.goto(url, { waitUntil: 'load' });
  await page.waitForTimeout(loadMs);
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.waitForTimeout(800);
  const count = await page.evaluate(install, properties);
  const atLoad = await page.evaluate(() => window.__scrolledState.read());
  await page.mouse.move(width / 2, height / 2);
  const started = Date.now();
  let scrollHeight = 0;
  for (;;) {
    await page.mouse.wheel(0, wheel);
    await page.waitForTimeout(frameMs);
    const [y, h, vh] = await page.evaluate(() => [Math.round(scrollY), document.documentElement.scrollHeight, innerHeight]);
    scrollHeight = h;
    if (y + vh >= h - 2 || Date.now() - started > 180000) break;
  }
  await page.waitForTimeout(settleMs);
  const atEnd = await page.evaluate(() => window.__scrolledState.read());
  const names = await page.evaluate(() => window.__scrolledState.names);
  const shown = await page.evaluate(() => window.__scrolledState.shown());
  const result = summarize({
    viewport: `${width}x${height}`,
    scrollHeight,
    properties,
    all: names,
    atLoad,
    atEnd,
    shown,
  });
  const text = JSON.stringify(result);
  if (out) writeFileSync(out, text);
  console.log(
    `${result.viewport}: ${count} elements, scroll height ${result.scroll_height}, ${result.changed.length} changed, ` +
      `${result.shown.length} shown at the end` +
      (out ? ` -> ${out}` : ''),
  );
} finally {
  await browser.close();
}
