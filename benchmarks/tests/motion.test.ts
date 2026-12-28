// The motions that a generated project plays (`src/semantic/motion`), in a real page.
import { afterAll, describe, expect, test } from "bun:test";
import { resolve } from "node:path";
import { launch, loadPlaywright } from "../src/parity/driver";

const lib = resolve(import.meta.dir, "../../src/semantic/motion");

/** `useMotion` as a script that starts it at once: React would do that when the page is there. */
async function script(motions: object) {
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
                    virtual(/^page$/, `import { useMotion } from "${lib}/motion.ts"; useMotion(${JSON.stringify(motions)})`);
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
