// Browser check for the spike: bun browser-check.ts <origin>   (a running `bun start` or `bun run dev`)
// Pass 1 loads the page with JavaScript disabled, so the DOM is the first HTML response and
// nothing has hydrated. It lists the linked stylesheets, finds the rule that sets the probe's
// padding in one of them through the CSSOM, and compares computed style with src/styles/probe.ts.
// Pass 2 loads it with JavaScript on and reports the same values plus console errors.
// Exit 1 on any mismatch. Playwright and Chromium are found the way docs/PARITY.md describes.
import { launch, loadPlaywright } from '../../../benchmarks/src/parity/driver'

// The values in src/styles/probe.ts, as computed style serializes them.
const EXPECTED: Record<string, string> = {
  color: 'rgb(12, 34, 56)',
  paddingTop: '13px',
  backgroundColor: 'rgb(250, 240, 230)',
  marginLeft: '7px',
  borderTopColor: 'rgb(200, 100, 50)',
  letterSpacing: '3px',
}

const origin = process.argv[2]
if (!origin) throw new Error('usage: bun browser-check.ts <origin>')

// Runs in the page. Returns the sheets linked from the document, where the padding rule
// lives (sheet and enclosing @layer names), and the probe's computed style.
function collect(keys: string[]) {
  const el = document.getElementById('probe')!
  const computed = getComputedStyle(el)
  let found: { sheet: string | null; owner: string; layers: string[] } | null = null
  const walk = (rules: CSSRuleList, sheet: CSSStyleSheet, layers: string[]) => {
    for (const rule of rules) {
      if (rule instanceof CSSStyleRule && rule.style.paddingTop === '13px' && el.matches(rule.selectorText)) {
        found ??= { sheet: sheet.href ?? (sheet.ownerNode as Element).id, owner: (sheet.ownerNode as Element).tagName.toLowerCase(), layers }
      } else if ('cssRules' in rule) {
        walk((rule as CSSGroupingRule).cssRules, sheet, rule instanceof CSSLayerBlockRule ? [...layers, rule.name] : layers)
      }
    }
  }
  for (const sheet of document.styleSheets) if (!sheet.disabled) walk(sheet.cssRules, sheet, [])
  return {
    links: [...document.querySelectorAll('link[rel="stylesheet"]')].map(l => l.getAttribute('href')),
    styleTags: document.querySelectorAll('style').length,
    className: el.className,
    rule: found,
    computed: Object.fromEntries(keys.map(k => [k, computed[k as keyof CSSStyleDeclaration]])),
  }
}

const browser = await launch(loadPlaywright())
let failed = false
try {
  for (const javaScriptEnabled of [false, true]) {
    const context = await browser.newContext({ javaScriptEnabled, viewport: { width: 1280, height: 800 } })
    const page = await context.newPage()
    const errors: string[] = []
    page.on('console', (m: any) => { if (m.type() === 'error') errors.push(m.text()) })
    page.on('pageerror', (e: Error) => errors.push(String(e)))
    const response = await page.goto(origin + '/', { waitUntil: javaScriptEnabled ? 'networkidle' : 'load' })
    const result = await page.evaluate(collect, Object.keys(EXPECTED))
    const mismatches = Object.entries(EXPECTED).filter(([k, v]) => result.computed[k] !== v).map(([k, v]) => `${k}: expected ${v}, got ${result.computed[k]}`)
    // Before hydration the rule must come from a stylesheet the first response links.
    const linked = result.rule?.owner === 'link'
    if (mismatches.length || errors.length || (!javaScriptEnabled && !linked)) failed = true
    console.log(JSON.stringify({ pass: javaScriptEnabled ? 'hydrated' : 'no-javascript', status: response.status(), ...result, ruleInLinkedSheet: linked, mismatches, errors }, null, 2))
    await context.close()
  }
} finally {
  await browser.close()
}
process.exit(failed ? 1 : 0)
