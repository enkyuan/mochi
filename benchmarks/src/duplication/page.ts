// One page of the original or of the rebuilt site, open in a real browser.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { PNG } from "pngjs";
import { scrollTo } from "../parity/driver";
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
    /** The texts of a page as the visit found them that the copy was made from, and where. */
    captured?: (route: string, viewport: Viewport) => ShownText[] | null;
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

/** A scene drawn by a software renderer starves its page, so it stops after this on both sites. */
const DRAWING_MS = 3000;
const LOAD_MS = 45_000;

const withoutSlash = (path: string) => path.replace(/(.)\/$/, "$1");
const pathOf = (url: URL) => url.pathname + url.search;
/** What names a page of a site, with or without a slash at the end. */
export const placeOf = (url: URL) => withoutSlash(url.pathname) + url.search;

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

export class OpenPage {
    readonly errors: string[] = [];
    /** Whether the page had come to rest when its last picture was taken. */
    still = true;
    /** Files on their way. A picture that arrives late moves what is below it. */
    private readonly loading = new Set<unknown>();
    /** Where an action would have led that was stopped: to another site, or to a new tab. */
    private stopped: string | null = null;
    private constructor(
        readonly site: Site,
        private readonly context: any,
        readonly page: any,
    ) {}

    /** Open a page as someone who was never there: nothing is remembered from an earlier visit. */
    static async open(browser: any, site: Site, route: string, viewport: Viewport) {
        const look = { viewport, deviceScaleFactor: 1, colorScheme: "light" };
        const context = await browser.newContext({ ...look, serviceWorkers: "block" });
        const page = await context.newPage();
        const opened = new OpenPage(site, context, page);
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
        await page.addInitScript(stopDrawing, DRAWING_MS);
        await page.addInitScript(installProbe);
        const known = site.pages?.find((page) => page.route === route);
        const address = site.origin + (known ? pathOf(known.address) : route);
        await page
            .goto(address, { waitUntil: "load", timeout: LOAD_MS })
            .catch((error: Error) => opened.errors.push(error.message.split("\n")[0]));
        // Asking a page that goes on to another one fails.
        await page.evaluate(() => document.fonts.ready).catch(() => {});
        await opened.atRest(1000);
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
                this.stopped = this.place(url) + (newTab ? " in a new tab" : "");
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
        let picture: Buffer = await this.page.screenshot();
        this.still = false;
        for (const end = Date.now() + patience; !this.still && Date.now() < end; ) {
            await this.page.waitForTimeout(150);
            const next: Buffer = await this.page.screenshot();
            this.still = next.equals(picture) && !this.loading.size;
            picture = next;
        }
        return PNG.sync.read(picture);
    }

    texts(everywhere = false): Promise<ShownText[]> {
        return this.page.evaluate((all: boolean) => duplicationProbe.texts(all), everywhere);
    }
    async links(): Promise<Link[]> {
        const links: ShownLink[] = await this.page.evaluate(() => duplicationProbe.links());
        return links.map(({ href, ...link }) => ({ ...link, to: this.destination(href) }));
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

    /** Where an address leads: on the site itself without the host, which the two do not share. */
    private place(url: URL): string {
        if (url.origin !== this.site.origin && !this.site.own?.(url)) return url.origin + pathOf(url);
        const page = this.site.pages?.find(({ asked }) => placeOf(asked) === placeOf(url));
        return placeOf(page?.address ?? url);
    }
    private destination(href: string): string {
        const url = URL.parse(href);
        return url && /^https?:$/.test(url.protocol) ? this.place(url) + url.hash : href;
    }
    address(): string {
        return this.place(new URL(this.page.url()));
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

    /** Scroll as a visitor would and let the page come to rest. Below its end a page is empty. */
    async scrolledTo(y: number): Promise<PNG> {
        await this.page.evaluate((top: number) => {
            if (document.documentElement.scrollHeight - innerHeight >= top) return;
            const end = document.documentElement.appendChild(document.createElement("mochi-end"));
            end.style.cssText = `position: absolute; top: ${top + innerHeight - 1}px; width: 1px; height: 1px`;
        }, y);
        await scrollTo(this.page, y);
        // What happens to be under the pointer would look hovered, sooner on one site than on the other.
        await this.page.mouse.move(-1, -1);
        const picture = await this.atRest(500);
        // Wheels and smooth scrollers stop up to a pixel off, which moves the edge of every letter.
        return (await this.scrolled()) === y ? picture : this.movedTo(y);
    }
    /** Scroll until an element is in the middle: no header covers it there, and both sites show it alike. */
    async scrolledToward(element: any): Promise<PNG> {
        const y: number = await element.evaluate((e: Element) => {
            const { top, height } = e.getBoundingClientRect();
            const last = document.documentElement.scrollHeight - innerHeight;
            return Math.round(Math.max(0, Math.min(last, scrollY + top - (innerHeight - height) / 2)));
        });
        return this.scrolledTo(y);
    }
    /** Scroll at once and leave the pointer where it is. */
    async movedTo(y: number): Promise<PNG> {
        await this.page.evaluate((top: number) => window.scrollTo({ top, behavior: "instant" }), y);
        return this.atRest(0);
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
    pages: { url: string; final_url?: string; source_evidence?: string[] }[];
}
interface CapturedNode {
    kind: string;
    parent: number;
    value?: string;
    bounds?: { x: number; y: number } | null;
}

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
    const source = host(new URL(manifest.source));
    const own = (url: URL) => host(url) === source;
    const pages = manifest.pages.map(({ url, final_url, source_evidence }) => {
        const address = new URL(final_url ?? url);
        return { route: withoutSlash(address.pathname), address, asked: new URL(url), visits: source_evidence };
    });
    return {
        own,
        pages,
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
         * What the texts of a page were when it was captured. The files of a capture are
         * downloaded after the visits, and a site can shuffle its cards or try another headline
         * on every request.
         */
        captured(route: string, { width, height }: Viewport): ShownText[] | null {
            const page = pages.find((page) => page.route === route);
            const visit = page?.visits?.find((file) => file.endsWith(`-${width}x${height}.json`));
            if (!visit) return null;
            const texts = new Map<number, ShownText>();
            const nodes: CapturedNode[] = read(visit).nodes;
            nodes.forEach(({ kind, parent, value, bounds }, i) => {
                const holder = texts.get(parent);
                // An element between two texts keeps them apart, as in the probe.
                if (holder) holder.text += kind === "text" ? value : " ";
                const [x, y] = [bounds?.x ?? 0, bounds?.y ?? 0].map(Math.round);
                if (kind !== "text") texts.set(i, { text: "", x, y });
            });
            return [...texts.values()]
                .map((shown) => ({ ...shown, text: shown.text.replace(/\s+/g, " ").trim() }))
                .filter(({ text }) => text);
        },
    };
}
