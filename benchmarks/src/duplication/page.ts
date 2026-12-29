// One page of the original or of the rebuilt site, open in a real browser.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { PNG } from "pngjs";
import { scrollTo } from "../parity/driver";
import { installClock, type FrameClock, type Way } from "./clock";
import { installProbe, type Control, type ShownLink, type ShownText, type States } from "./probe";

export interface Viewport {
    width: number;
    height: number;
}
export interface Answer {
    status: number;
    contentType: string;
    body: Buffer | string;
}
export interface Site {
    origin: string;
    /** Answers instead of the network, for the site itself and for other hosts. */
    answer?: (url: URL) => Answer | null;
    /** Whether an address is one of the site, whose pages can write it out in full. */
    own?: (url: URL) => boolean;
    /** The pages of a site that can answer from another address than the one asked for. */
    pages?: SitePage[];
    /** What a page showed to the visit that the copy was made from. */
    captured?: (route: string, viewport: Viewport) => Visit | undefined;
    /** When the site was captured, in milliseconds. Its pages are told that it is that time. */
    capturedAt?: number;
}
export interface Visit {
    texts: ShownText[];
    links: Link[];
}
export interface SitePage {
    /** What the copy calls it, after the address that answered. */
    route: string;
    address: URL;
    /** The address that led there. A capture stores the page under this one. */
    asked: URL;
}

/** A link and where it leads: a path of the site, or a full address. */
export type Link = Omit<ShownLink, "href"> & { to: string };

/** Saves a picture for whoever reads the report. */
export type Keep = (name: string, picture: PNG) => void;

/** What a page showed at a place and how it got there, so that another can do it alike. In frames. */
export interface Stop {
    y: number;
    picture: PNG;
    /** Whether the page had come to rest. */
    still: boolean;
    /** How old the page was when the scrolling began. */
    begun: number;
    /** From there to the picture. */
    after: number;
    way: Way;
}
declare const mochiClock: FrameClock;

/** A scene drawn by a software renderer starves its page, so it stops after this on both sites. */
const DRAWING_MS = 3000;
const LOAD_MS = 45_000;
/** Another visit may take so many frames longer to load a page. */
const SPARE = 90;

const squeeze = (text: string) => text.replace(/\s+/g, " ").trim();
const withoutSlash = (path: string) => path.replace(/(.)\/$/, "$1");
const pathOf = (url: URL) => url.pathname + url.search;
/** What names a page of a site, with or without a slash at the end. */
export const placeOf = (url: URL) => withoutSlash(url.pathname) + url.search;

/** Where an address leads: on the site itself without the host, which the two sites do not share. */
function placeOn(site: Site, url: URL): string {
    if (url.origin !== site.origin && !site.own?.(url)) return url.origin + pathOf(url);
    const page = site.pages?.find(({ asked }) => placeOf(asked) === placeOf(url));
    return placeOf(page?.address ?? url);
}
function destinationOn(site: Site, href: string): string {
    const url = URL.parse(href);
    return url && /^https?:$/.test(url.protocol) ? placeOn(site, url) + url.hash : href;
}

function stopDrawing(after: number) {
    const kinds = globalThis as unknown as Record<string, { prototype: any } | undefined>;
    const draws = ["drawArrays", "drawElements", "drawArraysInstanced", "drawElementsInstanced"];
    const wipes = ["clear", "clearBufferfv", "blitFramebuffer"];
    for (const kind of ["WebGLRenderingContext", "WebGL2RenderingContext"])
        for (const name of [...draws, ...wipes]) {
            const original = kinds[kind]?.prototype[name];
            if (!original) continue;
            kinds[kind]!.prototype[name] = function (...args: unknown[]) {
                if (draws.includes(name)) this.firstDrawn ??= performance.now();
                if (this.firstDrawn && performance.now() - this.firstDrawn > after) return;
                return original.apply(this, args);
            };
        }
}

/** Sets the clock of a page back. It goes on from there, and what measures how long waits as before. */
function setBack(by: number) {
    const Real = Date;
    globalThis.Date = new Proxy(Real, {
        construct: (_, args, made) => Reflect.construct(Real, args.length ? args : [Real.now() - by], made),
        apply: () => new Real(Real.now() - by).toString(),
        get: (_, name) => (name === "now" ? () => Real.now() - by : Reflect.get(Real, name)),
    });
}

export class OpenPage {
    readonly errors: string[] = [];
    /** Whether the page had come to rest when its last picture was taken. */
    still = true;
    /** At which frame the last picture was taken. */
    private pictured = 0;
    /** Files on their way. A picture that arrives late moves what is below it. */
    private readonly loading = new Set<unknown>();
    /** Where an action would have led that was stopped: to another site, or to a new tab. */
    private stopped: string | null = null;
    private constructor(
        readonly site: Site,
        private readonly context: any,
        readonly page: any,
        /** Its time goes by frames and can be stopped. */
        private readonly byFrames: boolean,
    ) {}

    /**
     * Open a page as someone who was never there: nothing is remembered from an earlier visit. With
     * an `age` its time goes by frames and stands still after so many, or, at 0, after some to spare.
     */
    static async open(browser: any, site: Site, route: string, viewport: Viewport, age?: number) {
        const byFrames = age !== undefined;
        const look = { viewport, deviceScaleFactor: 1, colorScheme: "light" };
        const context = await browser.newContext({ ...look, serviceWorkers: "block" });
        const page = await context.newPage();
        const opened = new OpenPage(site, context, page, byFrames);
        page.on("pageerror", (error: Error) => opened.errors.push(error.message.slice(0, 200)));
        page.on("request", (request: unknown) => opened.loading.add(request));
        for (const end of ["requestfinished", "requestfailed"])
            page.on(end, (request: unknown) => opened.loading.delete(request));
        context.on("page", (tab: any) => {
            opened.stopped ??= "a new tab";
            tab.close().catch(() => {});
        });
        await context.route("**/*", (route: any) => opened.answer(route));
        // Not handed on, a socket connects to nothing.
        await context.routeWebSocket("**/*", () => {});
        if (byFrames) await page.addInitScript(installClock);
        await page.addInitScript(stopDrawing, DRAWING_MS);
        await page.addInitScript(installProbe);
        // A page that says what day it is said another one when it was captured.
        if (site.capturedAt) await page.addInitScript(setBack, Date.now() - site.capturedAt);
        const known = site.pages?.find((page) => page.route === route);
        const address = site.origin + (known ? pathOf(known.address) : route);
        await page
            .goto(address, { waitUntil: "load", timeout: LOAD_MS })
            .catch((error: Error) => opened.errors.push(error.message.split("\n")[0]));
        // Asking a page that goes on to another one fails.
        await page.evaluate(() => document.fonts.ready).catch(() => {});
        if (!age) await opened.atRest(1000);
        if (byFrames) await opened.stopAt(age || (await opened.stopAt(0)) + SPARE);
        for (const end = Date.now() + 2000; age && opened.loading.size && Date.now() < end; )
            await page.waitForTimeout(50);
        opened.stopped = null;
        return opened;
    }

    /** The server of the site answers, or what was recorded. No other host is asked for anything. */
    private answer(route: any) {
        const request = route.request();
        const url = new URL(request.url());
        const own = url.origin === this.site.origin;
        if (request.isNavigationRequest()) {
            const frame = frameOf(request);
            const newTab = frame?.page() !== this.page;
            if (newTab || (!own && !frame.parentFrame())) {
                this.stopped = placeOn(this.site, url) + (newTab ? " in a new tab" : "");
                return route.abort("aborted");
            }
        }
        const page = own && this.site.pages?.find(({ address }) => pathOf(address) === pathOf(url));
        const asked = page ? new URL(pathOf(page.asked), url) : url;
        const answer = this.site.answer?.(asked);
        if (answer) return route.fulfill(answer);
        const goes = own || ["data:", "blob:"].includes(url.protocol);
        return goes ? route.continue(page ? { url: asked.href } : {}) : route.abort();
    }

    /** What the viewport shows once nothing loads or moves any more, or after `patience`. */
    async atRest(least: number, patience = 2000): Promise<PNG> {
        await this.page.waitForTimeout(least);
        let picture = await this.pictureNow();
        this.still = false;
        for (const end = Date.now() + patience; !this.still && Date.now() < end; ) {
            await this.page.waitForTimeout(150);
            const next = await this.pictureNow();
            this.still = next.equals(picture) && !this.loading.size;
            picture = next;
        }
        return PNG.sync.read(picture);
    }
    /** A picture of this frame, or of one to come. */
    private async pictureNow(at?: number): Promise<Buffer> {
        if (!this.byFrames) return this.page.screenshot();
        this.pictured = await this.page.evaluate((frame?: number) => mochiClock.hold(frame), at);
        const picture = await this.page.screenshot();
        await this.goOn();
        return picture;
    }
    private goOn(): Promise<void> {
        return this.page.evaluate(() => mochiClock.goOn());
    }

    texts(everywhere = false): Promise<ShownText[]> {
        return this.page.evaluate((all: boolean) => duplicationProbe.texts(all), everywhere);
    }
    async links(): Promise<Link[]> {
        const links: ShownLink[] = await this.page.evaluate(() => duplicationProbe.links());
        return links.map(({ href, ...link }) => ({ ...link, to: destinationOn(this.site, href) }));
    }
    controls(): Promise<Control[]> {
        return this.page.evaluate(() => duplicationProbe.controls());
    }
    async control({ key, nth }: Control) {
        const handle = await this.page.evaluateHandle(
            ([k, n]: [string, number]) => duplicationProbe.find(k, n),
            [key, nth],
        );
        return handle.asElement();
    }
    /** Nothing once the control is no longer there. */
    states(element: any): Promise<States> {
        return element.evaluate((e: Element) => duplicationProbe.states(e)).catch(() => ({}));
    }

    address(): string {
        return placeOn(this.site, new URL(this.page.url()));
    }
    /** Where an action led that began at `address`; `null` when the page is still there. */
    left(address: string): string | null {
        const stopped = this.stopped;
        this.stopped = null;
        return stopped ?? (this.address() === address ? null : this.address());
    }

    scrolled(): Promise<number> {
        return this.page.evaluate(() => scrollY);
    }
    height(): Promise<number> {
        return this.page.evaluate(() => {
            for (const end of document.querySelectorAll("mochi-end")) end.remove();
            return document.documentElement.scrollHeight;
        });
    }

    /** Below its end a page is empty. */
    private reaching(y: number): Promise<void> {
        return this.page.evaluate((top: number) => {
            if (document.documentElement.scrollHeight - innerHeight >= top) return;
            const end = document.documentElement.appendChild(document.createElement("mochi-end"));
            end.style.cssText = `position: absolute; top: ${top + innerHeight - 1}px; width: 1px; height: 1px`;
        }, y);
    }
    /** Scroll as a visitor would and let the page come to rest. */
    async scrolledTo(y: number): Promise<PNG> {
        await this.reaching(y);
        await scrollTo(this.page, y);
        // What happens to be under the pointer would look hovered, sooner on one site than on the other.
        await this.page.mouse.move(-1, -1);
        const picture = await this.atRest(500);
        // Wheels and smooth scrollers stop up to a pixel off, which moves the edge of every letter.
        return (await this.scrolled()) === y ? picture : this.movedTo(y);
    }
    /** The same, and how it went. The time of the page stands still until the next place. */
    async stoppedAt(y: number): Promise<Stop> {
        const begun: number = await this.page.evaluate(() => {
            mochiClock.trace();
            mochiClock.goOn();
            return mochiClock.frame();
        });
        const picture = await this.scrolledTo(y);
        const way: Way = await this.page.evaluate(() => {
            mochiClock.hold();
            return mochiClock.traced();
        });
        return { y, picture, still: this.still, begun, after: this.pictured - begun, way };
    }
    /**
     * What this page shows when it is where another one was, at the same frame of its life, so that
     * what moves by itself has come as far. The wheel is turned as the other's was. `follows`: the
     * page itself is taken along the path of the other, whatever it makes of a wheel.
     */
    async alikeAt({ y, still, begun, after, way }: Stop, follows: boolean): Promise<PNG> {
        const from = await this.stopAt(begun);
        await this.reaching(y);
        await this.page.mouse.move(40, this.page.viewportSize().height / 2);
        if (follows) await this.page.evaluate((path: Way["path"]) => mochiClock.follow(path), way.path);
        for (const [frame, by] of way.wheel) {
            await this.stopAt(from + frame);
            await this.page.mouse.wheel(0, by);
        }
        // What the wheel left to do was done at once.
        await this.stopAt(from + (way.path.at(-1)?.[0] ?? 0));
        if ((await this.scrolled()) !== y) await this.jumpTo(y);
        await this.page.mouse.move(-1, -1);
        const before = still ? await this.pictureNow(from + after - 12) : null;
        let picture: PNG = PNG.sync.read(await this.pictureNow(from + after));
        // Where the other had come to rest, this one may take its time.
        if (before && (this.loading.size || !PNG.sync.read(before).data.equals(picture.data)))
            picture = await this.atRest(0);
        if ((await this.scrolled()) !== y) picture = await this.movedTo(y);
        await this.page.evaluate(() => mochiClock.hold());
        return picture;
    }
    /** Lets the time go on until a frame, or not at all if that is over. */
    private stopAt(frame: number): Promise<number> {
        return this.page.evaluate((at: number) => mochiClock.hold(at), frame);
    }
    /** Scroll until an element is in the middle: no header covers it there, and both sites show it alike. */
    async scrolledToward(element: any): Promise<PNG> {
        const y: number = await element.evaluate((e: Element) => {
            const { top, height } = e.getBoundingClientRect();
            const last = document.documentElement.scrollHeight - innerHeight;
            return Math.round(Math.max(0, Math.min(last, scrollY + top - (innerHeight - height) / 2)));
        });
        return y === (await this.scrolled()) ? this.atRest(0) : this.scrolledTo(y);
    }
    /** Scroll at once and leave the pointer where it is. */
    async movedTo(y: number): Promise<PNG> {
        await this.jumpTo(y);
        return this.atRest(0);
    }
    private jumpTo(y: number): Promise<void> {
        return this.page.evaluate((top: number) => window.scrollTo({ top, behavior: "instant" }), y);
    }

    async close() {
        // A file can still be on its way.
        await this.context.unrouteAll({ behavior: "ignoreErrors" });
        await this.context.close();
    }
}

/** The frame that asks. A new tab asks for its page before it has one. */
function frameOf(request: any) {
    try {
        return request.frame();
    } catch {
        return null;
    }
}

interface Manifest {
    source: string;
    capturedAt?: number;
    pages: { url: string; final_url?: string; source_evidence?: string[] }[];
}
interface CapturedNode {
    kind: string;
    parent: number | null;
    value?: string;
    tag?: string;
    attributes?: { name: string; value: string }[];
    bounds?: { x: number; y: number } | null;
}

/** The texts and links among the nodes of a visit, read and named as the probe does it. */
function readVisit(nodes: CapturedNode[], leadsTo: (href: string) => string): Visit {
    const attribute = (of: CapturedNode, name: string) => of.attributes?.find((a) => a.name === name)?.value;
    const found = nodes.map(() => ({ own: "", all: "", picture: "" }));
    for (const node of nodes) {
        const { kind, parent, value = "" } = node;
        // An element between two texts keeps them apart.
        if (parent !== null) found[parent].own += kind === "text" ? value : " ";
        for (let at = parent; at !== null; at = nodes[at].parent) {
            found[at].all += value;
            if (node.tag === "img") found[at].picture ||= attribute(node, "alt") ?? "";
        }
    }
    const visit: Visit = { texts: [], links: [] };
    for (const [i, node] of nodes.entries()) {
        const text = squeeze(found[i].own);
        const [x, y] = [node.bounds?.x ?? 0, node.bounds?.y ?? 0].map(Math.round);
        if (text) visit.texts.push({ text, x, y });
        const href = node.tag === "a" ? attribute(node, "href") : undefined;
        if (href === undefined) continue;
        const label = attribute(node, "aria-label") || squeeze(found[i].all) || found[i].picture;
        visit.links.push({ key: keyOf(label), label, to: leadsTo(href) });
    }
    return visit;
}
const keyOf = (label: string) => label.replace(/\s+/g, "").toLowerCase().slice(0, 80);

/** What a capture knows of the site that it was made from. */
export function readCapture(folder: string) {
    const read = (path: string) => JSON.parse(readFileSync(join(folder, path), "utf8"));
    const manifest: Manifest = read("manifest.json");
    const index = "site/.mochi-responses/index.json";
    const responses: Record<string, { file: string; content_type: string }> = existsSync(join(folder, index))
        ? read(index).responses
        : {};
    // `shop.test` that answers from `www.shop.test` is one site.
    const host = (url: URL) => url.host.replace(/^www\./, "");
    const { origin } = new URL(manifest.source);
    const own = (url: URL) => host(url) === host(new URL(origin));
    const pages = manifest.pages.map(({ url, final_url, source_evidence }) => {
        const address = new URL(final_url ?? url);
        return { route: withoutSlash(address.pathname), address, asked: new URL(url), visits: source_evidence };
    });
    return {
        origin,
        own,
        pages,
        capturedAt: manifest.capturedAt,
        /**
         * What the pages ask for by its full name: pictures on other hosts, files of the site
         * itself. The comparison must not ask those hosts, and a picture that is missing only
         * here would count against the copy.
         */
        answer(url: URL): Answer | null {
            const stored = responses[own(url) ? pathOf(url) : url.origin + pathOf(url)];
            if (!stored) return null;
            const body = readFileSync(join(folder, "site", stored.file));
            return { status: 200, contentType: stored.content_type, body };
        },
        /**
         * The files of a capture are downloaded after the visits, and a site can shuffle its cards
         * or try another headline on every request.
         */
        captured(route: string, { width, height }: Viewport): Visit | undefined {
            const page = pages.find((page) => page.route === route);
            const visit = page?.visits?.find((file) => file.endsWith(`-${width}x${height}.json`));
            if (!page || !visit) return undefined;
            return readVisit(read(visit).nodes, (href) => {
                const full = URL.parse(href, page.address)?.href ?? href;
                return destinationOn({ origin, own, pages }, full);
            });
        },
    };
}
