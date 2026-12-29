// How much of what one page paints does the other paint too?
import type { PNG } from "pngjs";
import { OpenPage, type Keep, type Link, type Site, type Viewport } from "./page";
import type { ShownText } from "./probe";

/** A pixel differs when one of its channels is further off than this (of 255). */
const TOLERANCE = 24;
/** A text is in place when it is at most this many pixels off. */
const PLACE = 4;
/** A page of more viewports than this is looked at in this many places, evenly spread. */
const MOST_VIEWS = 8;

/** `same` of `of`: pixels, characters or actions. */
export interface Share {
    same: number;
    of: number;
}
export const sum = (shares: Share[]): Share => ({
    same: shares.reduce((n, share) => n + share.same, 0),
    of: shares.reduce((n, share) => n + share.of, 0),
});
/** In percent, rounded down so that a miss never reads as the target. An empty share has none. */
export const percent = ({ same, of }: Share) => (of ? Math.floor((1000 * same) / of) / 10 : null);

type Picture = Pick<PNG, "data" | "width" | "height">;

const differs = (a: Uint8Array, i: number, b: Uint8Array, j: number) =>
    Math.abs(a[i] - b[j]) > TOLERANCE ||
    Math.abs(a[i + 1] - b[j + 1]) > TOLERANCE ||
    Math.abs(a[i + 2] - b[j + 2]) > TOLERANCE;

function mostCommonColour({ data }: Picture) {
    const count = new Map<number, number>();
    let most = 0;
    let colour = 0;
    for (let i = 0; i < data.length; i += 4) {
        const key = (data[i] << 16) | (data[i + 1] << 8) | data[i + 2];
        const n = (count.get(key) ?? 0) + 1;
        count.set(key, n);
        if (n > most) [most, colour] = [n, key];
    }
    return Uint8Array.of(colour >> 16, (colour >> 8) & 255, colour & 255);
}

/**
 * The pixels that match, of those that are painted on either side. Pixels in the original's most
 * common colour on both sides are empty background: a mostly white page must not score for that.
 */
export function matchingPixels(original: Picture, rebuilt: Picture): Share {
    const [a, b] = [original.data, rebuilt.data];
    if (a.length !== b.length) return { same: 0, of: Math.max(a.length, b.length) / 4 };
    const background = mostCommonColour(original);
    const share = { same: 0, of: 0 };
    for (let i = 0; i < a.length; i += 4) {
        if (!differs(a, i, background, 0) && !differs(b, i, background, 0)) continue;
        share.of++;
        if (!differs(a, i, b, i)) share.same++;
    }
    return share;
}

/** How much of the viewport an action changed, leaving out the box of the control itself. */
export function repaintedAround(before: Picture, after: Picture, box: Box): number {
    let changed = 0;
    for (let i = 0; i < before.data.length; i += 4) {
        if (!differs(before.data, i, after.data, i)) continue;
        const [x, y] = [(i / 4) % before.width, Math.floor(i / 4 / before.width)];
        if (x < box.x || x >= box.x + box.width || y < box.y || y >= box.y + box.height) changed++;
    }
    return changed / (before.data.length / 4);
}
interface Box {
    x: number;
    y: number;
    width: number;
    height: number;
}

/** Of the pixels an action changed on the original or on the rebuilt page, those alike after it. */
export function matchingChange(
    [a, b]: readonly [Picture, Picture],
    [nextA, nextB]: readonly [Picture, Picture],
): Share {
    const share = { same: 0, of: 0 };
    for (let i = 0; i < a.data.length; i += 4) {
        const changed = differs(a.data, i, nextA.data, i) || differs(b.data, i, nextB.data, i);
        if (!changed) continue;
        share.of++;
        if (!differs(nextA.data, i, nextB.data, i)) share.same++;
    }
    return share;
}

/** The characters of the original that the rebuilt page shows, and shows in the same place. */
export function matchingTexts(original: ShownText[], rebuilt: ShownText[]) {
    const left = new Map<string, ShownText[]>();
    for (const text of rebuilt) left.set(text.text, [...(left.get(text.text) ?? []), text]);
    const shown = { same: 0, of: 0 };
    const inPlace = { same: 0, of: 0 };
    for (const { text, x, y } of original) {
        shown.of += text.length;
        inPlace.of += text.length;
        const others = left.get(text) ?? [];
        const distance = (o: ShownText) => Math.max(Math.abs(o.x - x), Math.abs(o.y - y));
        const nearest = others.sort((a, b) => distance(a) - distance(b)).shift();
        if (!nearest) continue;
        shown.same += text.length;
        if (distance(nearest) <= PLACE) inPlace.same += text.length;
    }
    return { shown, inPlace };
}

/** The items of `next` that `before` did not have, counting repeated ones. */
export function newItems<T>(before: T[], next: T[], id: (item: T) => unknown = (item) => item) {
    const left = before.map((item) => id(item));
    return next.filter((item) => {
        const at = left.indexOf(id(item));
        if (at >= 0) left.splice(at, 1);
        return at < 0;
    });
}

/** A link of the original that the rebuilt page lacks, and where those of its name lead instead. */
export interface LostLink {
    label: string;
    to: string;
    instead: string[];
}
const nameAndPlace = ({ key, to }: Link) => `${key} ${to}`;

/**
 * The links of the original that the rebuilt page has too, with the same name and destination.
 * One that was not there when the site was `captured` says nothing about the copy.
 */
export function matchingLinks(original: Link[], rebuilt: Link[], captured = original): MatchingLinks {
    const later = newItems(captured, original, nameAndPlace);
    const judged = newItems(later, original, nameAndPlace);
    const others = newItems(judged, rebuilt, nameAndPlace);
    const lost = newItems(rebuilt, judged, nameAndPlace).map(({ key, label, to }) => {
        const instead = others.filter((other) => other.key === key).map((other) => other.to);
        return { label, to, instead: [...new Set(instead)] };
    });
    return { links: { same: judged.length - lost.length, of: judged.length }, lost, unjudged: later.length };
}
interface MatchingLinks {
    links: Share;
    lost: LostLink[];
    /** How many links the original did not have when it was captured. */
    unjudged: number;
}

/** What one viewport shows of a page. */
export interface View {
    /** How far the page is scrolled. */
    y: number;
    pixels: Share;
    textShown: Share;
    textInPlace: Share;
    /** The original against a second visit to itself: what a perfect copy would get. */
    itself: Record<"pixels" | "textInPlace", Share>;
    /** The texts of the original here against the visit that the copy was made from, where there was one. */
    captured: Share | null;
}

export interface PageLook extends MatchingLinks {
    route: string;
    width: number;
    /** From the top of the page to its bottom. */
    views: View[];
    heights: { original: number; rebuilt: number };
    /** Errors that the scripts of the rebuilt page raised. */
    errors: string[];
}

/** Compare one page at one width, from its top to its bottom. */
export async function comparePage(
    browser: any,
    original: Site,
    rebuilt: Site,
    route: string,
    viewport: Viewport,
    keep: Keep,
): Promise<PageLook> {
    const open = (site: Site, age: number) => OpenPage.open(browser, site, route, viewport, age);
    const first = await open(original, 0);
    const height = await first.height();
    const captured = original.captured?.(route, viewport);
    const texts = captured ? await first.texts(true) : [];
    const views: View[] = [];
    // Some links show only once the page is scrolled to them, others only until then.
    const links: Link[][] = [[], []];
    const readLinks = async (page: OpenPage, known: Link[]) =>
        known.push(...newItems(known, await page.links(), nameAndPlace));
    const lookFirst = async (y: number) => {
        const stop = await first.stoppedAt(y);
        const seen = await first.texts();
        await readLinks(first, links[0]);
        return { stop, seen };
    };
    const count = Math.min(MOST_VIEWS, Math.ceil(height / viewport.height));
    const furthest = Math.max(0, height - viewport.height);
    const places = Array.from({ length: count }, (_, at) =>
        Math.round((furthest * at) / Math.max(1, count - 1)),
    );
    // The original goes ahead. The others are opened a little later, know each time what it did, and
    // do it when they are as many frames old as it was.
    const stops: ReturnType<typeof lookFirst>[] = [];
    for (const y of places) stops.push((stops.at(-1) ?? Promise.resolve()).then(() => lookFirst(y)));
    const whole = Promise.all(stops);
    // Whoever waits for them below hears of it.
    whole.catch(() => {});
    const { begun } = (await stops[0]).stop;
    const [copy, second] = await Promise.all([rebuilt, original].map((site) => open(site, begun)));
    const lookAlike = async ({ stop, seen: seenA }: Awaited<ReturnType<typeof lookFirst>>) => {
        const { y, picture: a } = stop;
        const [b, again] = await Promise.all([copy.alikeAt(stop, true), second.alikeAt(stop, false)]);
        const [seenB, seenAgain] = await Promise.all([copy, second].map((page) => page.texts()));
        const { shown, inPlace } = matchingTexts(seenA, seenB);
        // A place without words of its own is judged by the words of the whole page.
        const here = texts.filter((text) => text.y >= y && text.y < y + viewport.height);
        views.push({
            y,
            pixels: matchingPixels(a, b),
            textShown: shown,
            textInPlace: inPlace,
            itself: { pixels: matchingPixels(a, again), textInPlace: matchingTexts(seenA, seenAgain).inPlace },
            captured: captured ? matchingTexts(here.length ? here : texts, captured.texts).inPlace : null,
        });
        await readLinks(copy, links[1]);
        keep(`at-${y}-original`, a);
        keep(`at-${y}-rebuilt`, b);
    };
    for (const stop of stops) await lookAlike(await stop);
    // The copy can go on below that, and the original can have grown on the way.
    const [end, other] = await Promise.all([first.height(), copy.height()]);
    const bottom = Math.max(end, other) - viewport.height;
    if (bottom > furthest + PLACE) await lookAlike(await lookFirst(bottom));
    await Promise.all([first, copy, second].map((page) => page.close()));
    return {
        route,
        width: viewport.width,
        views,
        heights: { original: end, rebuilt: other },
        ...matchingLinks(links[0], links[1], captured?.links),
        errors: [...new Set(copy.errors)],
    };
}
