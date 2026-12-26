// Does a control of the rebuilt site do what it does on the original?
import type { PNG } from "pngjs";
import { matchingChange, type Share } from "./look";
import { OpenPage, type Keep, type Site, type Viewport } from "./page";
import type { Control } from "./probe";

const ACTIONS = ["hover", "click"] as const;
export type Action = (typeof ACTIONS)[number];

/** What an action changed on a page. */
export interface Effect {
    found: boolean;
    appeared: string[];
    gone: string[];
    /** The control reports another state: `aria-expanded`, `aria-selected`, checked, … */
    state: boolean;
    /** The address the action led to, when it left the page. */
    left: string | null;
}

/** An action does the same when this share of the texts it shows and hides is the same. */
const ALIKE = 0.8;

export const changesSomething = (effect: Effect) =>
    effect.left !== null || effect.state || effect.appeared.length + effect.gone.length > 0;

export function sameEffect(original: Effect, rebuilt: Effect) {
    if (!rebuilt.found || original.left !== rebuilt.left) return false;
    if (original.left !== null) return true;
    const texts = (effect: Effect) =>
        new Set([...effect.appeared.map((t) => `+${t}`), ...effect.gone.map((t) => `-${t}`)]);
    const [a, b] = [texts(original), texts(rebuilt)];
    if (a.size === 0) return changesSomething(rebuilt);
    const shared = [...a].filter((text) => b.has(text)).length;
    return shared / Math.max(a.size, b.size) >= ALIKE;
}

/** The items of `next` that `before` did not have, counting repeated ones. */
export function newItems(before: string[], next: string[]) {
    const left = [...before];
    return next.filter((item) => {
        const at = left.indexOf(item);
        if (at >= 0) left.splice(at, 1);
        return at < 0;
    });
}

export interface ControlResult {
    route: string;
    width: number;
    control: string;
    role: string;
    action: Action;
    same: boolean;
    original: Effect;
    rebuilt: Effect;
    /** Of the pixels the action changed, those that look the same afterwards. */
    look: Share;
}

interface Acted {
    effect: Effect;
    before: PNG;
    after: PNG;
}

/** Hover a control, then click it. Each is measured against what the page showed just before. */
async function operate(page: OpenPage, control: Control): Promise<Record<Action, Acted>> {
    // A control that cannot be reached changes nothing, which is what the effect then says.
    const limit = { timeout: 2500 };
    const element = await page.control(control);
    await element?.scrollIntoViewIfNeeded(limit).catch(() => {});
    let before = await page.atRest(0);
    const words = async () => (await page.texts(true)).map((shown) => shown.text);
    const act = async (action: Action): Promise<Acted> => {
        const effect: Effect = { found: !!element, appeared: [], gone: [], state: false, left: null };
        const start = before;
        if (!element || (await element.evaluate((e: Element) => !e.isConnected).catch(() => true)))
            return { effect, before, after: before };
        const [address, texts, state] = [page.address(), await words(), await page.state(element)];
        await element[action](limit).catch(() => {});
        before = await page.atRest(500);
        // Reading a page while it goes to another one fails.
        const next = await words().catch(() => null);
        effect.left = page.left(address) ?? (next ? null : page.address());
        if (next && effect.left === null) {
            effect.appeared = newItems(texts, next);
            effect.gone = newItems(next, texts);
            effect.state = (await page.state(element)) !== state;
        }
        return { effect, before: start, after: before };
    };
    return { hover: await act("hover"), click: await act("click") };
}

/** Try the first controls of a page on both sites; keep the actions that change the original. */
export async function compareControls(
    browser: any,
    original: Site,
    rebuilt: Site,
    route: string,
    viewport: Viewport,
    most: number,
    keep: Keep,
): Promise<{ tried: number; results: ControlResult[] }> {
    const pages = await Promise.all(
        [original, rebuilt].map((site) => OpenPage.open(browser, site, route, viewport)),
    );
    const distinct = new Map<string, Control>();
    for (const control of await pages[0].controls()) {
        const kind = `${control.role} ${control.key}`;
        if (!distinct.has(kind)) distinct.set(kind, control);
    }
    const attempt = async (control: Control): Promise<ControlResult[]> => {
        const [a, b] = await Promise.all(pages.map((page) => operate(page, control)));
        const effects = ACTIONS.flatMap((action) => [a[action].effect, b[action].effect]);
        // The browser may move a page while its content grows; pictures need one place.
        const [at, other] = await Promise.all(pages.map((page) => page.scrolled()));
        if (at !== other && effects.every((effect) => effect.left === null))
            b.click.after = await pages[1].movedTo(at);
        if (effects.some(changesSomething)) await Promise.all(pages.map((page) => page.load()));
        return ACTIONS.filter((action) => changesSomething(a[action].effect)).map((action) => {
            const [was, is] = [a[action], b[action]];
            const name = `${action}-${control.key.replace(/[^a-z0-9]+/g, "-").slice(0, 40)}`;
            keep(`${name}-original`, was.after);
            keep(`${name}-rebuilt`, is.after);
            return {
                route,
                width: viewport.width,
                control: control.label,
                role: control.role,
                action,
                same: sameEffect(was.effect, is.effect),
                original: was.effect,
                rebuilt: is.effect,
                look: matchingChange([was.before, is.before], [was.after, is.after]),
            };
        });
    };
    const results: ControlResult[] = [];
    const tried = [...distinct.values()].slice(0, most);
    for (const control of tried) {
        const first = await attempt(control);
        // A rebuilt page may not have been ready for the first try.
        results.push(...(first.every((result) => result.same) ? first : await attempt(control)));
    }
    await Promise.all(pages.map((page) => page.close()));
    return { tried: tried.length, results };
}
