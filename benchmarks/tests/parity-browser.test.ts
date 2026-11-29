import { afterAll, describe, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { environment, findChromium, inject, launch, loadPlaywright, runState } from '../src/parity/driver';
import { REVEAL_TIMEOUT_MS } from '../src/parity/inventory';
import type { StateSpec } from '../src/parity/state';
import { runExample, verdict, VARIANTS } from '../src/parity/example';

// Real Chromium over the offline fixtures (no sockets). Reported as skipped, with the reason,
// when Playwright or the pinned browser is missing or cannot start (for example inside a sandbox).
// MOCHI_REQUIRE_BROWSER=1 turns that skip into a failure.
const out = mkdtempSync(join(tmpdir(), 'mochi-parity-example-'));
afterAll(() => rmSync(out, { recursive: true, force: true }));
let reason = '';
try { loadPlaywright(); findChromium(); } catch (e) { reason = (e as Error).message.split('\n')[0]; }
let outcome: Awaited<ReturnType<typeof runExample>> | undefined;
if (!reason) {
  try { outcome = await runExample(out, () => {}); } catch (e) { reason = 'browser did not start: ' + (e as Error).message.split('\n')[0]; }
}
const t = outcome ? test : test.skip;
if (!outcome) {
  if (process.env.MOCHI_REQUIRE_BROWSER === '1') test('a browser is required (MOCHI_REQUIRE_BROWSER=1)', () => { throw new Error(reason); });
  else console.warn('parity browser tests skipped: ' + reason);
}

describe('collector + driver on offline fixtures', () => {
  t('markup-only changes are accepted in every state', () => {
    for (const [state, status] of Object.entries(outcome!.candidate)) expect(['identical', 'minor_only'], state).toContain(status);
  });
  for (const v of VARIANTS) t(`${v.name}: rejected in ${v.seenIn}${v.unseenIn ? `, invisible in ${v.unseenIn}` : ''}`, () => {
    const r = outcome!.variants[v.name];
    expect(r.seenIn).toBe('different');
    expect(r.items.some(i => i.startsWith(v.expect)), r.items.join(', ')).toBe(true);
    if (v.unseenIn) expect(['identical', 'minor_only']).toContain(r.unseenIn!);
  });
  t('verdict() has no problems', () => expect(verdict(outcome!)).toEqual([]));
  t('the oracle executed every scheduled step of every fixture state (kappa = 1)', () => expect(outcome!.stepErrors).toEqual([]));
  t('run.json records the environment and its key', () => {
    const { env, envKey } = JSON.parse(readFileSync(join(out, 'run.json'), 'utf8'));
    expect(Object.keys(env).sort()).toEqual(['arch', 'bun', 'chromium', 'cpus', 'executableSha256', 'launchArgs', 'os', 'pinned', 'playwright']);
    if (!process.env.MOCHI_PLAYWRIGHT) expect(env.pinned).toBe(!process.env.MOCHI_CHROME);
    expect(env.executableSha256).toMatch(/^[0-9a-f]{64}$/);
    expect(envKey).toMatch(/^[0-9a-f]{64}$/);
  });
});

// Synthetic pages, one per cause class the corpus diagnosis found (docs/reports/2026-11-29-oracle-steps.md). Each click
// handler records event.isTrusted in the title, so a passing step is proven to be a real pointer click on that element.
const PAGES: Record<string, string> = {
  '/shadow': `<button>Menu</button><div id="host"></div><script>const r=host.attachShadow({mode:'open'});r.innerHTML='<span id="l">Open navigation</span><button aria-labelledby="l" aria-expanded="false">Menu</button>';const b=r.querySelector('button');b.onclick=e=>{b.setAttribute('aria-expanded','true');document.title='shadow '+e.isTrusted}</script>`,
  '/dupes': `${[0, 1, 2].map(i => `<button aria-expanded="false" onclick="document.title='dupe ${i} '+event.isTrusted">Open</button>`).join('')}<svg width="60" height="60"><foreignObject width="60" height="60"><p>in svg</p></foreignObject><linearGradient id="g"></linearGradient></svg>`,
  '/reveal': `<div style="height:3000px"></div><button id="r" aria-expanded="false" style="visibility:hidden">Later</button><div style="height:400px"></div><script>new IntersectionObserver(([x],o)=>{if(x.isIntersecting){o.disconnect();setTimeout(()=>r.style.visibility='visible',6000)}}).observe(r);r.onclick=e=>document.title='reveal '+e.isTrusted</script>`,
  '/inert': `<div inert><button aria-expanded="false" onclick="document.title='inert clicked'">Drawer</button></div>`,
  '/covered': `<button aria-expanded="false" onclick="document.title='covered clicked'">Under</button><div style="position:fixed;inset:0;background:#fff8"></div>`,
};
const synthetic: { title: Record<string, string>; errors: Record<string, string[]>; roundTrip: Record<string, { elements: number; failures: string[] }> } = { title: {}, errors: {}, roundTrip: {} };
const target = (name: string, nth = 0) => ({ tag: 'button', role: 'button', name, text: name, nth });
if (outcome) {
  const browser = await launch(loadPlaywright());
  const O = 'http://parity.test';
  const fixtures = resolve(import.meta.dir, '../fixtures/parity');
  const serve = (u: URL) => {
    if (PAGES[u.pathname]) return { status: 200, contentType: 'text/html', body: `<!doctype html><title>start</title><body style="margin:0">${PAGES[u.pathname]}</body>` };
    const [site, rel] = u.pathname.split('/').slice(1);
    try { return { status: 200, contentType: rel.endsWith('.css') ? 'text/css' : rel.endsWith('.png') ? 'image/png' : 'text/html', body: readFileSync(join(fixtures, site, rel || 'index.html')) }; } catch { return null; }
  };
  const go = async (name: string, route: string, steps: StateSpec['steps']) => {
    const r = await runState(browser, { origin: O, label: 'ref' }, { name, route, viewport: [800, 600], reducedMotion: false, phase: 'interaction', steps, tags: [] }, { allowedOrigins: [O], fulfill: serve, hashAssets: false });
    synthetic.title[name] = r.collection.facts['doc.title'] as string;
    synthetic.errors[name] = r.stepErrors;
  };
  await go('shadow', '/shadow', [{ op: 'click', target: { ...target('Open navigation'), text: 'Menu' } }]);
  await go('dupes', '/dupes', [{ op: 'click', target: target('Open', 2) }]);
  await go('reveal', '/reveal', [{ op: 'click', target: target('Later'), timeoutMs: REVEAL_TIMEOUT_MS }]);
  await go('reveal-default-timeout', '/reveal', [{ op: 'click', target: target('Later') }]);
  await go('inert', '/inert', [{ op: 'click', target: target('Drawer') }]);
  await go('covered', '/covered', [{ op: 'click', target: target('Under') }]);
  // invariant (a) in the real engine: every element of every page (shadow trees included) round-trips through describe/find
  const context = await browser.newContext();
  const page = await context.newPage();
  await page.route('**/*', (route: any) => { const f = serve(new URL(route.request().url())); return f ? route.fulfill(f) : route.fulfill({ status: 404, body: '' }); });
  for (const route of [...Object.keys(PAGES), '/reference/', '/candidate/']) {
    await page.goto(O + route);
    await inject(page);
    synthetic.roundTrip[route] = await page.evaluate(() => {
      const P = (globalThis as any).__mochiParity;
      const all: Element[] = [...document.querySelectorAll('*')];
      for (let i = 0; i < all.length; i++) if (all[i].shadowRoot) all.push(...all[i].shadowRoot!.querySelectorAll('*'));
      return { elements: all.length, failures: all.filter(e => P.find(P.describe(e)) !== e).map(e => JSON.stringify(P.describe(e))) };
    });
  }
  await context.close();
  await browser.close();
}

describe('oracle steps on synthetic pages, one per diagnosed cause class', () => {
  t('a control in an open shadow root is found by its labelledby name and clicked for real', () => {
    expect(synthetic.errors.shadow).toEqual([]);
    expect(synthetic.title.shadow).toBe('shadow true');
  });
  t('of three controls with one name, nth 2 is the one clicked', () => {
    expect(synthetic.errors.dupes).toEqual([]);
    expect(synthetic.title.dupes).toBe('dupe 2 true');
  });
  t('a target revealed 6 s after it scrolls into view is clicked with its step timeout, and fails with the 5 s default', () => {
    expect(synthetic.errors.reveal).toEqual([]);
    expect(synthetic.title.reveal).toBe('reveal true');
    expect(synthetic.errors['reveal-default-timeout']).toEqual(['click: click: Timeout 5000ms exceeded. [element is not visible]']);
    expect(synthetic.title['reveal-default-timeout']).toBe('start');
  });
  t('inert and covered targets are refused with the named check, never clicked another way', () => {
    expect(synthetic.errors.inert).toEqual(['click: click: Timeout 5000ms exceeded. [element is inert]']);
    expect(synthetic.errors.covered).toEqual(['click: click: Timeout 5000ms exceeded. [<div> intercepts pointer events]']);
    expect([synthetic.title.inert, synthetic.title.covered]).toEqual(['start', 'start']);
  });
  t('find(describe(e)) === e for every element of the synthetic and fixture pages, shadow trees and SVG included', () => {
    expect(Object.keys(synthetic.roundTrip).length).toBe(Object.keys(PAGES).length + 2);
    for (const [route, r] of Object.entries(synthetic.roundTrip)) {
      expect(r.elements, route).toBeGreaterThan(3);
      expect(r.failures, route).toEqual([]);
    }
  });
});

describe('browser pin (no browser needed)', () => {
  const pkg = resolve(import.meta.dir, '../node_modules/playwright-core');
  const pinned = `chromium_headless_shell-${JSON.parse(readFileSync(join(pkg, 'browsers.json'), 'utf8')).browsers.find((b: { name: string }) => b.name === 'chromium-headless-shell').revision}`;
  const withCache = async (shells: string[], run: (root: string) => unknown) => {
    const root = mkdtempSync(join(tmpdir(), 'mochi-pw-cache-'));
    for (const s of shells) { mkdirSync(join(root, s, 'any-platform'), { recursive: true }); writeFileSync(join(root, s, 'any-platform', 'chrome-headless-shell'), ''); }
    const keys = ['MOCHI_CHROME', 'MOCHI_PLAYWRIGHT', 'PLAYWRIGHT_BROWSERS_PATH', 'INIT_CWD'], saved = keys.map(k => process.env[k]);
    for (const k of keys) delete process.env[k];
    process.env.PLAYWRIGHT_BROWSERS_PATH = root;
    try { await run(root); } finally { keys.forEach((k, i) => { if (saved[i] === undefined) delete process.env[k]; else process.env[k] = saved[i]; }); rmSync(root, { recursive: true }); }
  };
  test('playwright-core is the exact version package.json pins', () => {
    const declared = JSON.parse(readFileSync(resolve(import.meta.dir, '../package.json'), 'utf8')).devDependencies['playwright-core'];
    expect(declared).toMatch(/^\d+\.\d+\.\d+$/);
    expect(JSON.parse(readFileSync(join(pkg, 'package.json'), 'utf8')).version).toBe(declared);
  });
  test('the launcher takes the shell of the pinned revision, not the newest cached one', async () => {
    await withCache(['chromium_headless_shell-1', pinned, 'chromium_headless_shell-999999'], root => expect(findChromium()).toBe(join(root, pinned, 'any-platform', 'chrome-headless-shell')));
  });
  test('the launcher throws when the pinned shell is missing, whatever else is cached', async () => {
    await withCache(['chromium_headless_shell-1', 'chromium_headless_shell-999999'], () => expect(launch(loadPlaywright())).rejects.toThrow(`${pinned}, the browser playwright-core`));
  });
  test('MOCHI_CHROME is an explicit override, recorded as unpinned under the same envKey when it is the same binary', async () => {
    const browser = { version: async () => 'stub' };
    await withCache([pinned], async root => {
      const own = await environment(browser);
      expect(own.env.pinned).toBe(true);
      process.env.MOCHI_CHROME = join(root, 'chrome-elsewhere');
      writeFileSync(process.env.MOCHI_CHROME, ''); // the bytes of the pinned stub, at another path
      expect(findChromium()).toBe(process.env.MOCHI_CHROME);
      const override = await environment(browser);
      expect(override.env.pinned).toBe(false);
      expect(override.envKey).toBe(own.envKey);
      writeFileSync(process.env.MOCHI_CHROME, 'another binary');
      expect((await environment(browser)).envKey).not.toBe(own.envKey);
    });
    await withCache([], async root => {
      process.env.MOCHI_CHROME = join(root, 'chrome-elsewhere');
      expect(await launch({ chromium: { launch: async (o: { executablePath: string }) => o.executablePath } })).toBe(process.env.MOCHI_CHROME);
    });
  });
  test('PLAYWRIGHT_BROWSERS_PATH is read as Playwright reads it: relative to INIT_CWD, and 0 as .local-browsers in the package', async () => {
    await withCache([pinned], root => {
      Object.assign(process.env, { INIT_CWD: root, PLAYWRIGHT_BROWSERS_PATH: '.' });
      expect(findChromium()).toBe(join(root, pinned, 'any-platform', 'chrome-headless-shell'));
    });
    const other = join('node_modules', 'playwright-core'), shell = join(other, '.local-browsers', 'chromium_headless_shell-7');
    await withCache([shell], async root => {
      writeFileSync(join(root, other, 'package.json'), JSON.stringify({ name: 'playwright-core', version: '0.0.0' }));
      writeFileSync(join(root, other, 'browsers.json'), JSON.stringify({ browsers: [{ name: 'chromium-headless-shell', revision: '7' }] }));
      Object.assign(process.env, { MOCHI_PLAYWRIGHT: join(root, 'node_modules'), PLAYWRIGHT_BROWSERS_PATH: '0' });
      expect(findChromium()).toBe(realpathSync(join(root, shell, 'any-platform', 'chrome-headless-shell'))); // require.resolve follows symlinks
      expect((await environment({ version: async () => 'stub' })).env).toMatchObject({ playwright: '0.0.0', pinned: false });
    });
  });
  test('without a browser the suite skips, and fails under MOCHI_REQUIRE_BROWSER=1', async () => {
    // The name filter selects the browser tests and the required-browser test, so the child never runs this test again.
    const run = (flag: string) => Bun.spawnSync([process.execPath, 'test', 'tests/parity-browser.test.ts', '-t', 'a browser is required|collector \\+ driver'], { cwd: resolve(import.meta.dir, '..'), env: { ...process.env, MOCHI_REQUIRE_BROWSER: flag }, stdout: 'pipe', stderr: 'pipe' });
    await withCache([], () => {
      const required = run('1'), optional = run('');
      expect(required.exitCode).toBe(1);
      expect(required.stderr.toString()).toMatch(new RegExp(`error: ${pinned}, the browser playwright-core .* is not installed[^]*\\(fail\\) a browser is required`));
      expect(optional.stderr.toString()).toContain(`parity browser tests skipped: ${pinned}, the browser playwright-core`);
      expect(optional.stderr.toString()).toContain(' 0 fail');
      expect(optional.exitCode).toBe(0);
    });
  });
});
