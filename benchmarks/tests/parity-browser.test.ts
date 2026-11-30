import { afterAll, describe, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { environment, findChromium, launch, loadPlaywright } from '../src/parity/driver';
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
  t('run.json records the environment and its key', () => {
    const { env, envKey } = JSON.parse(readFileSync(join(out, 'run.json'), 'utf8'));
    expect(Object.keys(env).sort()).toEqual(['arch', 'bun', 'chromium', 'cpus', 'executableSha256', 'launchArgs', 'os', 'pinned', 'playwright']);
    if (!process.env.MOCHI_PLAYWRIGHT) expect(env.pinned).toBe(!process.env.MOCHI_CHROME);
    expect(env.executableSha256).toMatch(/^[0-9a-f]{64}$/);
    expect(envKey).toMatch(/^[0-9a-f]{64}$/);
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
