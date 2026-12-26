// Does a control of the rebuilt site do what it does on the original?
import type { PNG } from "pngjs";
import { matchingChange, newItems, percent, repaintedAround, type Share } from "./look";
import { OpenPage, type Keep, type Site, type Viewport } from "./page";
import type { Control, States } from "./probe";

const ACTIONS = ["hover", "click"] as const;
export type Action = (typeof ACTIONS)[number];

/** What an action changed on a page. */
export interface Effect {
    found: boolean;
    appeared: string[];
    gone: string[];
    /** What the control says about itself afterwards, and which of that is new. */
    states: States;
    changed: string[];
    /** The page looks different around the control: another theme, another picture. */
    repainted: boolean;
    /** The address the action led to, when it left the page. */
    left: string | null;
}

const NOTHING = { appeared: [], gone: [], states: {}, changed: [], repainted: false, left: null };

/** An action does the same when this share, in percent, of what it changes is the same. */
const ALIKE = 80;
/** This share of the viewport has to change for a page to look different. */
const REPAINTED = 0.01;

const saysSomething = ({ appeared, gone }: Effect) => appeared.length + gone.length > 0;
export const changesSomething = (effect: Effect) =>
    effect.left !== null || effect.changed.length > 0 || effect.repainted || saysSomething(effect);

/** `look`: how much of what changed looks the same, or `null` where that cannot be told. */
export function sameEffect(original: Effect, rebuilt: Effect, look: Share | null) {
    if (!rebuilt.found || original.left !== rebuilt.left) return false;
    if (original.left !== null) return true;
    if (original.changed.some((name) => original.states[name] !== rebuilt.states[name])) return false;
    const texts = (effect: Effect) =>
        new Set([...effect.appeared.map((t) => `+${t}`), ...effect.gone.map((t) => `-${t}`)]);
    const [a, b] = [texts(original), texts(rebuilt)];
    // What shows and hides no words has to look the same.
    if (a.size + b.size === 0) return !look || (percent(look) ?? 100) >= ALIKE;
    const shared = [...a].filter((text) => b.has(text)).length;
    return (100 * shared) / Math.max(a.size, b.size) >= ALIKE;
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
    /** Did the page rest before and after? One that moves by itself looks different either way. */
    still: boolean;
    /** How far the page scrolled. */
    moved: number;
}

/** Hover a control, then click it. Each is measured against what the page showed just before. */
async function operate(page: OpenPage, control: Control): Promise<Record<Action, Acted>> {
    const element = await page.control(control);
    let picture = await (element ? page.scrolledToward(element) : page.atRest(0));
    const words = async () => (await page.texts(true)).map((shown) => shown.text);
    const act = async (action: Action): Promise<Acted> => {
        const effect: Effect = { ...NOTHING, found: !!element };
        const acted: Acted = { effect, before: picture, after: picture, still: page.still, moved: 0 };
        if (!element || (await element.evaluate((e: Element) => !e.isConnected).catch(() => true))) return acted;
        const [address, at] = [page.address(), await page.scrolled()];
        const [texts, states] = [await words(), await page.states(element)];
        const box = (await element.boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
        const reached = await element[action]({ timeout: 2500 }).then(
            () => true,
            () => false,
        );
        picture = await page.atRest(500);
        // Reading a page while it goes to another one fails.
        const next = await words().catch(() => null);
        effect.left = page.left(address) ?? (next ? null : page.address());
        if (next && effect.left === null) {
            // Looking for a way to a control that is covered scrolls the page, which is not its effect.
            if (!reached) picture = await page.movedTo(at);
            effect.appeared = newItems(texts, next);
            effect.gone = newItems(next, texts);
            effect.states = await page.states(element);
            effect.changed = Object.keys(effect.states).filter((name) => effect.states[name] !== states[name]);
            acted.still &&= page.still;
            effect.repainted = acted.still && repaintedAround(acted.before, picture, box) >= REPAINTED;
            acted.moved = (await page.scrolled().catch(() => at)) - at;
        }
        return { ...acted, after: picture };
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
    const open = (site: Site) => OpenPage.open(browser, site, route, viewport);
    const listed = await open(original);
    const distinct = new Map<string, Control>();
    for (const control of await listed.controls()) {
        const kind = `${control.role} ${control.key}`;
        if (!distinct.has(kind)) distinct.set(kind, control);
    }
    await listed.close();
    /** Each try gets new pages, so that nothing of an earlier one is left on them or in their storage. */
    const attempt = async (control: Control) => {
        const pages = await Promise.all([open(original), open(rebuilt)]);
        const [a, b] = await Promise.all(pages.map((page) => operate(page, control)));
        // While its content grows the browser may move a page; pictures need one place.
        const apart = a.click.moved - b.click.moved;
        if (apart && saysSomething(a.click.effect) && b.click.effect.left === null)
            b.click.after = await pages[1].movedTo((await pages[1].scrolled()) + apart);
        await Promise.all(pages.map((page) => page.close()));
        return ACTIONS.filter((action) => changesSomething(a[action].effect)).map((action) => {
            const [was, is] = [a[action], b[action]];
            const look = matchingChange([was.before, is.before], [was.after, is.after]);
            const result: ControlResult = {
                route,
                width: viewport.width,
                control: control.label,
                role: control.role,
                action,
                same: sameEffect(was.effect, is.effect, was.still ? look : null),
                original: was.effect,
                rebuilt: is.effect,
                look,
            };
            return { result, pictures: [was.after, is.after] };
        });
    };
    const results: ControlResult[] = [];
    const tried = [...distinct.values()].slice(0, most);
    for (const control of tried) {
        const first = await attempt(control);
        // A rebuilt page may not have been ready for the first try. A miss stays one when the
        // original does nothing the second time.
        const second = first.every(({ result }) => result.same) ? [] : await attempt(control);
        for (const action of ACTIONS) {
            const [one, two] = [first, second].map((tries) => tries.find(({ result }) => result.action === action));
            const best = one?.result.same ? one : (two ?? one);
            if (!best) continue;
            results.push(best.result);
            const name = `${action}-${control.key.replace(/[^a-z0-9]+/g, "-").slice(0, 40)}`;
            keep(`${name}-original`, best.pictures[0]);
            keep(`${name}-rebuilt`, best.pictures[1]);
        }
    }
    return { tried: tried.length, results };
}
