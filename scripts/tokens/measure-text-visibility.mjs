#!/usr/bin/env bun
// How much of a page's text is visible at load, at any time while scrolling it top to bottom, and
// at the bottom, in headless Chromium (real wheel events, like collect-scrolled-state.mjs).
//
//   bun scripts/tokens/measure-text-visibility.mjs <url> [--viewport 1440x900] [--json]
//
// Text elements are elements with non-whitespace text of their own, outside <head>. One is
// visible when neither it nor an ancestor has display none or opacity 0 and its own computed
// visibility is not hidden. Run it on the original and on the generated app and compare the
// "after scroll" lines. Bun only: playwright-core and Chromium are found and launched by the
// parity driver (see collect-scrolled-state.mjs).
//
//   bun scripts/tokens/measure-text-visibility.mjs --capture <dir> [--json]
//
// Offline, no browser: every text element a capture snapshot records as hidden (own visibility
// hidden, display none or opacity below 1% on it or an ancestor) is put in one class, first that
// applies (`classifyHiddenText`):
//   revealed      the scrolled-state file lists it as shown at the bottom, and it or an ancestor
//                 changed at the bottom of the trace (once-only or reversible; without a trace,
//                 a `changed` entry)
//   panel         it or an ancestor is a dialog, menu, listbox, tab panel or tooltip (role or tag),
//                 inert, aria-hidden, a <details>, or the target of an aria-controls
//   duplicate     the element at the same path in another viewport's snapshot of the page is
//                 visible (a responsive variant)
//   pinned        it or an ancestor is fixed or sticky in the snapshot, or changed only on the way
//                 (a transient trace entry): a step of a pinned story, shown while scrolling
//   never         none of these: hidden in every capture and never shown by the scroll
// The scrolled-state file is the live one, else the replay one; without either, nothing is revealed.
// A file that records its source must name this capture's manifest.json and snapshot by sha256
// (a file left from before a recapture, or a URL-mode one, is refused, as `mochi check-evidence`
// refuses it; a file from before sources were recorded is used). The other rules on
// scrolled-state files are check-evidence's, so run it on the capture first.
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { launch, loadPlaywright } from '../../benchmarks/src/parity/driver.ts';

const argValue = (name, fallback) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : fallback;
};

const PANEL_ROLES = new Set(['dialog', 'alertdialog', 'menu', 'menubar', 'listbox', 'tabpanel', 'tooltip']);

/** Element view of a capture snapshot: per element node its parent element, child path below <body>, attributes, computed style. */
function elementView(snapshot) {
  const { nodes } = snapshot;
  const table = snapshot.styles;
  const style = (i) => {
    if (Array.isArray(table)) return table[i] || {};
    const out = {};
    for (const [k, v] of table.maps[i] || []) out[table.strings[k]] = table.strings[v];
    return out;
  };
  const els = new Map();
  const kids = new Map();
  nodes.forEach((n, i) => {
    if (n.kind !== 'element') {
      if (n.kind === 'text' && n.parent != null && els.has(n.parent) && (n.value || '').trim()) els.get(n.parent).text = true;
      return;
    }
    const attrs = Object.fromEntries((n.attributes || []).map((a) => [a.name.toLowerCase(), a.value]));
    els.set(i, { i, parent: els.has(n.parent) ? n.parent : null, tag: (n.tag || '').toLowerCase(), attrs, style: style(n.style), text: false, path: null });
    if (n.parent != null) kids.set(n.parent, [...(kids.get(n.parent) || []), i]);
  });
  const body = [...els.values()].find((e) => e.tag === 'body');
  const byPath = new Map();
  (function walk(p, path) {
    (kids.get(p) || []).forEach((c, k) => {
      const q = path ? `${path}.${k}` : String(k);
      els.get(c).path = q;
      byPath.set(q, els.get(c));
      walk(c, q);
    });
  })(body ? body.i : -1, '');
  const chain = (e) => { const out = []; for (let x = e; x; x = x.parent == null ? null : els.get(x.parent)) out.push(x); return out; };
  // Same rule as the in-browser count: own visibility, or display none / opacity 0 on the chain.
  const hidden = (e) => {
    if (e.style.visibility === 'hidden') return 'visibility';
    for (const x of chain(e)) {
      if (x.style.display === 'none') return 'display';
      if (parseFloat(x.style.opacity) < 0.01) return 'opacity';
    }
    return null;
  };
  return { els, byPath, chain, hidden };
}

/**
 * Classify the hidden text elements of one snapshot. `scrolled` is its scrolled-state file (or
 * null), `others` the snapshots of the same page at other viewports.
 */
export function classifyHiddenText(snapshot, scrolled, others = []) {
  const v = elementView(snapshot);
  const otherViews = others.map(elementView);
  const shown = new Set(scrolled?.shown || []);
  const kinds = new Map((scrolled?.trace?.entries || []).map((e) => [e.path, e.kind]));
  const changed = new Set((scrolled?.changed || []).map((c) => c[0]));
  const controlled = new Set();
  for (const e of v.els.values()) for (const id of (e.attrs['aria-controls'] || '').split(/\s+/)) if (id) controlled.add(id);
  const counts = { visibility: 0, display: 0, opacity: 0 };
  const classes = { revealed: 0, pinned: 0, panel: 0, duplicate: 0, never: 0 };
  const items = [];
  for (const e of v.els.values()) {
    if (!e.text || !e.path) continue;
    const why = v.hidden(e);
    if (!why) continue;
    counts[why] += 1;
    const up = v.chain(e).filter((x) => x.path);
    let cls = 'never';
    const endChanged = (x) => (scrolled?.trace ? ['once', 'reversible'].includes(kinds.get(x.path)) : changed.has(x.path));
    if (shown.has(e.path) && up.some(endChanged)) cls = 'revealed';
    else if (up.some((x) => PANEL_ROLES.has(x.attrs.role) || ['dialog', 'details'].includes(x.tag) || 'inert' in x.attrs || x.attrs['aria-hidden'] === 'true' || (x.attrs.id && controlled.has(x.attrs.id)))) cls = 'panel';
    else if (otherViews.some((o) => { const t = o.byPath.get(e.path); return t && t.tag === e.tag && !o.hidden(t); })) cls = 'duplicate';
    else if (up.some((x) => ['fixed', 'sticky'].includes(x.style.position) || kinds.get(x.path) === 'transient')) cls = 'pinned';
    classes[cls] += 1;
    items.push([e.path, e.tag, why, cls]);
  }
  return { hidden: counts, classes, items };
}

/** classifyHiddenText for every snapshot of a capture, reading its scrolled-state files. */
export function hiddenTextReport(capture) {
  const pages = join(capture, 'reconstruction', 'pages');
  const files = readdirSync(pages).filter((n) => n.endsWith('.json')).sort();
  const read = (f) => JSON.parse(readFileSync(f, 'utf8'));
  const sha256 = (f) => createHash('sha256').update(readFileSync(f)).digest('hex');
  const manifest = sha256(join(capture, 'manifest.json'));
  return files.map((name) => {
    const page = name.replace(/-\d+x\d+\.json$/, '');
    const others = files.filter((n) => n !== name && n.replace(/-\d+x\d+\.json$/, '') === page).map((n) => read(join(pages, n)));
    const live = join(capture, 'reconstruction', 'scrolled', name);
    const replay = join(capture, 'reconstruction', 'scrolled', 'replay', name);
    const file = existsSync(live) ? live : existsSync(replay) ? replay : null;
    const scrolled = file ? read(file) : null;
    const source = scrolled?.source;
    if (source && (source.captureManifestSha256 !== manifest || source.snapshotSha256 !== sha256(join(pages, name))))
      throw new Error(`${file} does not name this capture's manifest and snapshot (recaptured since, or not collected with --capture): collect it again with collect-scrolled-state.mjs --capture`);
    const { hidden, classes } = classifyHiddenText(read(join(pages, name)), scrolled, others);
    return { name, scrolled: scrolled ? scrolled.source?.kind || 'unknown' : null, hidden, classes };
  });
}

if (import.meta.main && argValue('--capture', '')) {
  const report = hiddenTextReport(argValue('--capture', ''));
  if (process.argv.includes('--json')) console.log(JSON.stringify(report));
  else
    for (const r of report)
      console.log(`${r.name} (scrolled: ${r.scrolled ?? 'none'}): hidden ${JSON.stringify(r.hidden)} -> ${JSON.stringify(r.classes)}`);
} else if (import.meta.main) {
  const url = process.argv[2];
  if (!url || url.startsWith('--')) {
    console.error('usage: measure-text-visibility.mjs <url> [--viewport 1440x900] [--json] | --capture <dir> [--json]');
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
  const browser = await launch(pw);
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
}
