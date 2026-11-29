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
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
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

// Runs in the page, after collect-scrolled-state.js is loaded into it: name every element below
// <body> by its child path (`elementPaths`) and read the properties.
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
  // Evaluated, not added as a <script> tag: a page's Content-Security-Policy does not apply.
  await page.evaluate(readFileSync(join(here, 'collect-scrolled-state.js'), 'utf8'));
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
