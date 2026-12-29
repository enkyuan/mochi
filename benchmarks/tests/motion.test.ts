// The motions that a generated project plays (`src/semantic/motion`), in a real page.
import { afterAll, describe, expect, test } from "bun:test";
import { resolve } from "node:path";
import { launch, loadPlaywright } from "../src/parity/driver";

const lib = resolve(import.meta.dir, "../../src/semantic/motion");

/** A hook as a script that starts it at once: React would do that when the page is there. */
async function script(motions: object, hook = "useMotion", file = "motion") {
    const built = await Bun.build({
        entrypoints: ["page"],
        plugins: [
            {
                name: "page",
                setup(build) {
                    const virtual = (filter: RegExp, contents: string) => {
                        build.onResolve({ filter }, ({ path }) => ({ path, namespace: "virtual" }));
                        build.onLoad({ filter, namespace: "virtual" }, () => ({ contents, loader: "js" }));
                    };
                    virtual(/^react$/, "export const useEffect = (run) => void run()");
                    virtual(/^page$/, `import { ${hook} } from "${lib}/${file}.ts"; ${hook}(${JSON.stringify(motions)})`);
                },
            },
        ],
    });
    return built.outputs[0].text();
}

let browser: Awaited<ReturnType<typeof launch>> | undefined;
let reason = "";
try {
    browser = await launch(loadPlaywright());
} catch (error) {
    reason = (error as Error).message.split("\n")[0];
    if (process.env.MOCHI_REQUIRE_BROWSER !== "1") console.warn(`motion tests skipped: ${reason}`);
}
afterAll(() => browser?.close());
const t = browser || process.env.MOCHI_REQUIRE_BROWSER === "1" ? test : test.skip;

describe("a page of 700 pixels", () => {
    const markup = `<style>body { margin: 0; height: 700px } p { position: absolute; top: 640px; margin: 0; opacity: 0 }
header { position: fixed; top: 0 }</style><header data-motion="away">Shop</header><p data-motion="rise">Text</p>`;
    const motions = {
        rise: { steps: [[-0.6, { opacity: 1 }]] },
        away: { steps: [[0.05, { opacity: 0 }]], back: "up", scene: "whole-page" },
    };
    /** What is seen of the header and of the text after scrolling to each of these places. */
    async function seen(height: number, places: number[]) {
        if (!browser) throw new Error(reason);
        const page = await browser.newPage({ viewport: { width: 800, height } });
        try {
            await page.setContent(markup);
            await page.addScriptTag({ content: await script(motions) });
            const looks: string[][] = [];
            for (const place of places) {
                await page.evaluate((y: number) => scrollTo(0, y), place);
                await page.waitForTimeout(150);
                looks.push(await page.evaluate(() => ["header", "p"].map((name) => getComputedStyle(document.querySelector(name)!).opacity)));
            }
            return looks;
        } finally {
            await page.close();
        }
    }

    t("shows everything in a window that it fits, where nothing can be scrolled", async () => {
        expect(await seen(1000, [0])).toEqual([["1", "1"]]);
    });

    t("shows its text once it is scrolled there, and takes it back on the way up", async () => {
        expect(await seen(600, [0, 100, 0])).toEqual([
            ["1", "0"],
            ["0", "1"],
            ["1", "0"],
        ]);
    });
});

describe("a drawing that goes on moving", () => {
    const markup = `<style>body { margin: 0; height: 3000px } div { position: absolute; top: 1000px }</style>
<div data-scene="story"><svg data-moving="rays" viewBox="0 0 100 100" width="100" height="100"><g><path d="M 0 0 H 10"/></g><path d="M 0 0 H 20"/></svg></div>`;
    // The line gets longer for a second, and starts anew. The dot is there for the middle of that.
    const parts = [
        { shape: "path 2", names: ["d"], from: 0, every: 1000, frames: [[0, ["M 0 0 H 20"]], [1000, ["M 0 0 H 120"]]] },
        {
            added: { inside: "g 1", tag: "path", look: { fill: "red", d: "M 0 0 H 1" } },
            names: ["style opacity"], from: 250, every: 1000,
            frames: [[250, ["0"]], [300, ["1"]], [700, ["1"]], [750, ["0"]]],
        },
    ];
    async function open(sizes: object, reducedMotion: "reduce" | "no-preference" = "no-preference", late = 0) {
        if (!browser) throw new Error(reason);
        const page = await browser.newPage({ viewport: { width: 800, height: 600 }, reducedMotion });
        await page.route("http://site.test/**", async (route: any) => {
            if (!route.request().url().endsWith("/rays.json")) return route.fulfill({ contentType: "text/html", body: markup });
            await new Promise((done) => setTimeout(done, late));
            return route.fulfill({ json: parts });
        });
        await page.goto("http://site.test/");
        await page.addScriptTag({ content: await script({ rays: { scene: "story", sizes } }, "useMoving", "moving") });
        const lines = () =>
            page.evaluate(() => [...document.querySelectorAll("path")].map((path) => Number(path.getAttribute("d")!.split("H ")[1])));
        return { page, lines };
    }

    t("begins at its place, comes back to where it was, and stops out of sight", async () => {
        const { page, lines } = await open({ 0: [-0.5, "/rays.json"] });
        try {
            await page.evaluate(() => scrollTo(0, 600));
            await page.waitForTimeout(300);
            // The dot is added to the group, and the names go on meaning the same shapes.
            expect(await lines()).toEqual([10, 1, 20]);
            await page.evaluate(() => scrollTo(0, 800));
            const seen: number[] = [];
            const shown = new Set<string>();
            for (let i = 0; i < 40; i++) {
                await page.waitForTimeout(50);
                seen.push((await lines())[2]);
                shown.add(await page.evaluate(() => (document.querySelector("[data-added]") as SVGElement).style.opacity));
            }
            const falls = seen.filter((long, i) => i > 0 && long < seen[i - 1]).length;
            expect(falls).toBeGreaterThanOrEqual(1);
            expect(falls).toBeLessThanOrEqual(4);
            expect(Math.max(...seen)).toBeGreaterThan(90);
            expect(Math.max(...seen)).toBeLessThanOrEqual(120);
            expect(shown.has("0") && shown.has("1")).toBe(true);
            await page.evaluate(() => scrollTo(0, 0));
            await page.waitForTimeout(200);
            const still = await lines();
            await page.waitForTimeout(200);
            expect(await lines()).toEqual(still);
        } finally {
            await page.close();
        }
    });

    t("is as far as if its file had been there at once", async () => {
        const { page } = await open({ 0: [-2, "/rays.json"] }, "no-preference", 400);
        try {
            const first = await page.evaluate(
                () =>
                    new Promise<number>((done) => {
                        const path = [...document.querySelectorAll("path")].at(-1)!;
                        const long = () => Number(path.getAttribute("d")!.split("H ")[1]);
                        new MutationObserver(() => long() > 20 && done(long())).observe(path, { attributes: true });
                        scrollTo(0, 800);
                    }),
            );
            // A tenth of a second is ten pixels. The line began at 20.
            expect(first).toBeGreaterThan(50);
        } finally {
            await page.close();
        }
    });

    t("stands still where nothing is known, and for those who asked for less motion", async () => {
        for (const [sizes, wish] of [[{ 0: null }, "no-preference"], [{ 0: [-1, "/rays.json"] }, "reduce"]] as const) {
            const { page, lines } = await open(sizes, wish);
            try {
                await page.evaluate(() => scrollTo(0, 800));
                await page.waitForTimeout(400);
                expect(await lines()).toEqual([10, 20]);
            } finally {
                await page.close();
            }
        }
    });
});
