// How much of what one page paints does the other paint too?
import type { PNG } from "pngjs";
import { OpenPage, type Keep, type Site, type Viewport } from "./page";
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

/** How many characters of `texts` another visit has too, in the same order. */
export function inTheSameOrder(texts: string[], other: string[]): Share {
    let best: number[] = Array(other.length + 1).fill(0);
    for (const text of texts) {
        const next = [0];
        for (const [i, there] of other.entries())
            next.push(Math.max(best[i + 1], next[i], there === text ? best[i] + text.length : 0));
        best = next;
    }
    return { same: best[other.length], of: texts.reduce((n, text) => n + text.length, 0) };
}

/** What one viewport shows of a page. */
export interface View {
    /** How far the page is scrolled. */
    y: number;
    pixels: Share;
    textShown: Share;
    textInPlace: Share;
    /** The original against a second visit to itself: what a perfect copy would get. */
    itself: Share;
}

export interface PageLook {
    route: string;
    width: number;
    /** From the top of the page to its bottom. */
    views: View[];
    heights: { original: number; rebuilt: number };
    /** The original against the visit that the copy was made from, where there was one. */
    captured: Share | null;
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
    const pages = await Promise.all(
        [original, rebuilt, original].map((site) => OpenPage.open(browser, site, route, viewport)),
    );
    const heights = await Promise.all(pages.map((page) => page.height()));
    const captured = original.captured?.(route, viewport);
    const texts = captured ? (await pages[0].texts(true)).map(({ text }) => text) : [];
    const count = Math.min(MOST_VIEWS, Math.ceil(heights[0] / viewport.height));
    const furthest = Math.max(0, heights[0] - viewport.height);
    const views: View[] = [];
    for (let at = 0; at < count; at++) {
        const y = count === 1 ? 0 : Math.round((furthest * at) / (count - 1));
        const [a, b, again] = await Promise.all(pages.map((page) => page.scrolledTo(y)));
        const [seenA, seenB] = await Promise.all([pages[0].texts(), pages[1].texts()]);
        const { shown, inPlace } = matchingTexts(seenA, seenB);
        views.push({
            y,
            pixels: matchingPixels(a, b),
            textShown: shown,
            textInPlace: inPlace,
            itself: matchingPixels(a, again),
        });
        keep(`at-${y}-original`, a);
        keep(`at-${y}-rebuilt`, b);
    }
    await Promise.all(pages.map((page) => page.close()));
    return {
        route,
        width: viewport.width,
        views,
        heights: { original: heights[0], rebuilt: heights[1] },
        captured: captured ? inTheSameOrder(texts, captured) : null,
        errors: [...new Set(pages[1].errors)],
    };
}
