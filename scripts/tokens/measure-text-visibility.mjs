#!/usr/bin/env bun
// How much of a page's text is visible at load, at any time while scrolling it top to bottom, and
// at the bottom, in headless Chromium (real wheel events, like collect-scrolled-state.mjs).
//
//   bun scripts/tokens/measure-text-visibility.mjs <url> [--viewport 1440x900] [--json]
//
// Text elements are elements with non-whitespace text of their own, outside <head>. One is
// visible when neither it nor an ancestor has display none or opacity 0 and its own computed
// visibility is not hidden. Run it on the original and on the generated app and compare the
// "after scroll" lines. Bun only: playwright-core and Chromium are found like the parity driver.
import { findChromium, loadPlaywright } from '../../benchmarks/src/parity/driver.ts';

const argValue = (name, fallback) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const url = process.argv[2];
if (!url || url.startsWith('--')) {
  console.error('usage: measure-text-visibility.mjs <url> [--viewport 1440x900] [--json]');
  process.exit(2);
}
const [width, height] = argValue('--viewport', '1440x900').split('x').map(Number);

// In the page: classify every text element; remember which were ever visible.
const install = () => {
  const els = [...document.body.querySelectorAll('*')].filter((el) => {
    if (['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE'].includes(el.tagName)) return false;
    return [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
  });
  const ever = new Set();
  const classify = (el) => {
    if (getComputedStyle(el).visibility === 'hidden') return 'visibility';
    for (let e = el; e; e = e.parentElement) {
      const c = getComputedStyle(e);
      if (c.display === 'none') return 'display';
      if (parseFloat(c.opacity) < 0.01) return 'opacity';
    }
    return 'visible';
  };
  window.__text = {
    count: () => {
      const out = { text: els.length, visible: 0, opacity: 0, visibility: 0, display: 0 };
      els.forEach((el, i) => {
        const k = classify(el);
        out[k] += 1;
        if (k === 'visible') ever.add(i);
      });
      out.everVisible = ever.size;
      return out;
    },
    sample: () => els.forEach((el, i) => classify(el) === 'visible' && ever.add(i)),
  };
};

const pw = loadPlaywright();
const browser = await pw.chromium.launch({
  executablePath: findChromium(),
  args: ['--no-sandbox', '--use-gl=angle', '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'],
});
try {
  const page = await (await browser.newContext({ viewport: { width, height }, colorScheme: 'dark' })).newPage();
  await page.goto(url, { waitUntil: 'load' });
  await page.waitForTimeout(6000);
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.waitForTimeout(800);
  await page.evaluate(install);
  const atLoad = await page.evaluate(() => window.__text.count());
  await page.mouse.move(width / 2, height / 2);
  const started = Date.now();
  for (let step = 0; ; step++) {
    await page.mouse.wheel(0, 80);
    await page.waitForTimeout(40);
    if (step % 8 === 0) await page.evaluate(() => window.__text.sample());
    const [y, h, vh] = await page.evaluate(() => [Math.round(scrollY), document.documentElement.scrollHeight, innerHeight]);
    if (y + vh >= h - 2 || Date.now() - started > 180000) break;
  }
  await page.waitForTimeout(3000);
  const afterScroll = await page.evaluate(() => window.__text.count());
  const result = { url, viewport: `${width}x${height}`, atLoad, afterScroll };
  if (process.argv.includes('--json')) console.log(JSON.stringify(result));
  else {
    const line = (n, c) => `${n}: ${c.visible} of ${c.text} visible (hidden: opacity ${c.opacity}, visibility ${c.visibility}, display ${c.display}); ever visible while scrolling ${c.everVisible}`;
    console.log(`${url} at ${width}x${height}`);
    console.log(line('at load      ', atLoad));
    console.log(line('after scroll ', afterScroll));
  }
} finally {
  await browser.close();
}
