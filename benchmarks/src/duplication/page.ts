// One page of the original or of the rebuilt site, open in a real browser.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { PNG } from "pngjs";
import { scrollTo } from "../parity/driver";
import { installProbe, type Control, type ShownText } from "./probe";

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
    /** The texts of a page as the visit found them that the copy was made from, and where. */
    captured?: (route: string, viewport: Viewport) => ShownText[] | null;
}

/** Saves a picture for whoever reads the report. */
export type Keep = (name: string, picture: PNG) => void;

/** A scene drawn by a software renderer starves its page, so it stops after this on both sites. */
const DRAWING_MS = 3000;
const LOAD_MS = 45_000;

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
    /** Files on their way. A picture that arrives late moves what is below it. */
    private readonly loading = new Set<unknown>();
    private constructor(
        readonly site: Site,
        readonly route: string,
        private readonly context: any,
        readonly page: any,
    ) {}

    static async open(browser: any, site: Site, route: string, viewport: Viewport) {
        const context = await browser.newContext({ viewport, deviceScaleFactor: 1, colorScheme: "light" });
        const page = await context.newPage();
        const opened = new OpenPage(site, route, context, page);
        page.on("pageerror", (error: Error) => opened.errors.push(error.message.slice(0, 200)));
        page.on("request", (request: unknown) => opened.loading.add(request));
        for (const end of ["requestfinished", "requestfailed"])
            page.on(end, (request: unknown) => opened.loading.delete(request));
        await page.route("**/*", (route: any) => {
            const url = new URL(route.request().url());
            const answer = site.answer?.(url);
            if (answer) return route.fulfill(answer);
            const own = url.origin === site.origin || ["data:", "blob:"].includes(url.protocol);
            return own ? route.continue() : route.abort();
        });
        await page.addInitScript(stopDrawing, DRAWING_MS);
        await page.addInitScript(installProbe);
        await opened.load();
        return opened;
    }

    /** Load the page (again) and let it come to rest. */
    async load() {
        await this.page
            .goto(this.site.origin + this.route, { waitUntil: "load", timeout: LOAD_MS })
            .catch((error: Error) => this.errors.push(error.message.split("\n")[0]));
        await this.page.evaluate(() => document.fonts.ready);
        await this.atRest(1000);
    }

    /** What the viewport shows once nothing loads or moves any more, or after `patience`. */
    async atRest(least: number, patience = 2000): Promise<PNG> {
        await this.page.waitForTimeout(least);
        let picture: Buffer = await this.page.screenshot();
        for (const end = Date.now() + patience; Date.now() < end; ) {
            await this.page.waitForTimeout(150);
            const next: Buffer = await this.page.screenshot();
            if (next.equals(picture) && !this.loading.size) break;
            picture = next;
        }
        return PNG.sync.read(picture);
    }

    texts(everywhere = false): Promise<ShownText[]> {
        return this.page.evaluate((all: boolean) => duplicationProbe.texts(all), everywhere);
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
    /** What a control says about itself; empty once it is no longer there. */
    state(element: any): Promise<string> {
        return element.evaluate((e: Element) => duplicationProbe.state(e)).catch(() => "");
    }
    /** The address without the host, which the two sites do not share. */
    address(): string {
        const url = new URL(this.page.url());
        return url.pathname.replace(/(.)\/$/, "$1") + url.search;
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
    /** Scroll at once and leave the pointer where it is. */
    async movedTo(y: number): Promise<PNG> {
        await this.page.evaluate((top: number) => window.scrollTo({ top, behavior: "instant" }), y);
        return this.atRest(0);
    }

    close() {
        return this.context.close();
    }
}

/**
 * What a capture holds of the addresses its pages ask by their full name: pictures on other hosts,
 * files of the captured site itself. The comparison must not ask those hosts, and a picture that
 * is missing only here would count against the copy.
 */
export function recordedAnswers(capture: string): Site["answer"] {
    const site = join(capture, "site");
    const index = join(site, ".mochi-responses/index.json");
    if (!existsSync(index)) return undefined;
    const read = (path: string) => JSON.parse(readFileSync(path, "utf8"));
    const responses: Record<string, { file: string; content_type: string }> = read(index).responses;
    const captured = new URL(read(join(capture, "manifest.json")).source).origin;
    return (url) => {
        const path = url.pathname + url.search;
        const stored = responses[url.origin === captured ? path : url.origin + path];
        if (!stored) return null;
        const body = readFileSync(join(site, stored.file));
        return { status: 200, contentType: stored.content_type, body };
    };
}

interface CapturedNode {
    kind: string;
    parent: number;
    value?: string;
    bounds?: { x: number; y: number } | null;
}

/**
 * What the texts of a page were when it was captured. The files of a capture are downloaded after
 * the visits, and a site can shuffle its cards or try another headline on every request.
 */
export function capturedTexts(capture: string): Site["captured"] {
    const read = (path: string) => JSON.parse(readFileSync(join(capture, path), "utf8"));
    const pathOf = (url: string) => new URL(url).pathname.replace(/(.)\/$/, "$1");
    const pages: { url: string; source_evidence?: string[] }[] = read("manifest.json").pages;
    return (route, { width, height }) => {
        const page = pages.find(({ url }) => pathOf(url) === route.replace(/(.)\/$/, "$1"));
        const visit = page?.source_evidence?.find((file) => file.endsWith(`-${width}x${height}.json`));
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
    };
}
