import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { PNG } from "pngjs";
import { installClock, type FrameClock } from "../src/duplication/clock";
import { compareControls, sameEffect, type Effect } from "../src/duplication/controls";
import { measureLegibility, utilityOf } from "../src/duplication/legibility";
import {
    comparePage,
    matchingChange,
    matchingLinks,
    matchingPixels,
    matchingTexts,
    newItems,
    percent,
    repaintedAround,
    sum,
    type Share,
} from "../src/duplication/look";
import { OpenPage, readCapture, type Site } from "../src/duplication/page";
import { missingPages, projectReport, Stages } from "../src/duplication/stages";
import { checks, report, statusOf, type Measured } from "../src/duplication/verdict";
import { findChromium, launch, loadPlaywright } from "../src/parity/driver";

const scratch = mkdtempSync(join(tmpdir(), "mochi-duplication-"));
afterAll(() => rmSync(scratch, { recursive: true, force: true }));
function write(name: string, files: Record<string, string>) {
    const root = join(scratch, name);
    for (const [path, text] of Object.entries(files)) {
        mkdirSync(dirname(join(root, path)), { recursive: true });
        writeFileSync(join(root, path), text);
    }
    return root;
}

/** A picture of single pixels: `w`hite, `b`lack, `r`ed, or white with a trace of grey. */
function picture(pixels: string) {
    const image = new PNG({ width: pixels.length, height: 1 });
    const colours: Record<string, number[]> = { w: [255, 255, 255], b: [0, 0, 0], r: [255, 0, 0], g: [240, 240, 240] };
    [...pixels].forEach((pixel, i) => image.data.set([...colours[pixel], 255], i * 4));
    return image;
}

describe("serving a project", () => {
    /** A project whose server is this program. */
    function served(program: string) {
        const project = mkdtempSync(join(tmpdir(), "mochi-served-"));
        mkdirSync(join(project, ".output/server"), { recursive: true });
        writeFileSync(join(project, "package.json"), `{"scripts":{"start":"bun .output/server/index.mjs"}}`);
        writeFileSync(join(project, ".output/server/index.mjs"), program);
        const stages = new Stages(join(project, "out"), "mochi");
        const end = () => {
            stages.stop();
            rmSync(project, { recursive: true, force: true });
        };
        return stages.serveProject(project).finally(end);
    }
    const listen = `const server = Bun.serve({ port: process.env.PORT, hostname: process.env.HOST, fetch: () => new Response("here") });`;

    test("its address is the one that it says", async () => {
        const address = await served(`${listen} console.log("➜ Listening on: " + server.url);`);
        expect(address).toMatch(/^http:\/\/127\.0\.0\.1:\d+$/);
    });

    test("another program that answers at its port is not taken for it", async () => {
        const taken = `${listen} setTimeout(() => { console.error("the port is taken"); process.exit(1); }, 700);`;
        await expect(served(taken)).rejects.toThrow("the port is taken");
    });
});

describe("look", () => {
    test("empty background earns nothing, and what is painted on either side counts", () => {
        expect(matchingPixels(picture("wwwwbb"), picture("wwwwbb"))).toEqual({ same: 2, of: 2 });
        expect(matchingPixels(picture("wwwwbb"), picture("wwwwbr"))).toEqual({ same: 1, of: 2 });
        expect(matchingPixels(picture("wwwwbb"), picture("wwbbww"))).toEqual({ same: 0, of: 4 });
        expect(matchingPixels(picture("wwwwbb"), picture("ggggbb"))).toEqual({ same: 2, of: 2 });
        expect(percent(matchingPixels(picture("ww"), picture("ww")))).toBeNull();
        expect(matchingPixels(picture("wb"), picture("w"))).toEqual({ same: 0, of: 2 });
    });
    test("after an action only the pixels that it changed count", () => {
        const before = [picture("wbw"), picture("wbw")] as const;
        expect(matchingChange(before, [picture("wbr"), picture("wbr")])).toEqual({ same: 1, of: 1 });
        expect(matchingChange(before, [picture("wbr"), picture("wbw")])).toEqual({ same: 0, of: 1 });
        expect(matchingChange(before, before)).toEqual({ same: 0, of: 0 });
    });
    test("each text is matched once, with the nearest of the same words", () => {
        const at = (text: string, x: number, y = 0) => ({ text, x, y });
        const original = [at("four", 0), at("four", 100), at("gone!", 0)];
        const { shown, inPlace } = matchingTexts(original, [at("four", 103), at("four", 40)]);
        expect(shown).toEqual({ same: 8, of: 13 });
        expect(inPlace).toEqual({ same: 4, of: 13 });
    });
    test("a repeated text that appears once more is new", () => {
        expect(newItems(["a", "b"], ["b", "a", "a"])).toEqual(["a"]);
        expect(newItems(["a", "a"], ["a"])).toEqual([]);
    });
    test("a link is there when one of the same name leads to the same place", () => {
        const link = (label: string, to: string) => ({ key: label.toLowerCase(), label, to });
        const more = link("More", "/blog");
        const original = [more, more, link("Pricing", "/pricing"), link("Log in", "https://app.test/login")];
        expect(matchingLinks(original, original)).toEqual({ links: { same: 4, of: 4 }, lost: [], unjudged: 0 });
        const rebuilt = [more, link("Pricing", "/"), link("Pricing", "/"), link("Terms", "https://app.test/login")];
        expect(matchingLinks(original, rebuilt)).toEqual({
            links: { same: 1, of: 4 },
            lost: [
                { label: "More", to: "/blog", instead: [] },
                { label: "Pricing", to: "/pricing", instead: ["/"] },
                { label: "Log in", to: "https://app.test/login", instead: [] },
            ],
            unjudged: 0,
        });
        // The second "More" and "Pricing" were not there when the site was captured.
        expect(matchingLinks(original, rebuilt, [more, original[3]])).toEqual({
            links: { same: 1, of: 2 },
            lost: [{ label: "Log in", to: "https://app.test/login", instead: [] }],
            unjudged: 2,
        });
    });
    test("percentages are rounded down", () => {
        expect(percent({ same: 899_999, of: 1_000_000 })).toBe(89.9);
        expect(percent(sum([{ same: 1, of: 2 }, { same: 2, of: 2 }]))).toBe(75);
    });
});

describe("controls", () => {
    const effect = (change: Partial<Effect> = {}): Effect => ({
        found: true,
        appeared: [],
        gone: [],
        states: {},
        changed: [],
        repainted: false,
        left: null,
        ...change,
    });
    const becomes = (expanded: string) => effect({ states: { expanded }, changed: ["expanded"] });
    test("an action does the same when it shows the same texts or leads to the same page", () => {
        const opened = effect({ appeared: ["a", "b", "c", "d", "e"] });
        // Where there are words, how the page looks after it decides nothing.
        const same = (original: Effect, rebuilt: Effect) => sameEffect(original, rebuilt, { same: 0, of: 100 });
        expect(same(opened, opened)).toBe(true);
        expect(same(opened, effect({ appeared: ["a", "b", "c", "d"] }))).toBe(true);
        expect(same(opened, effect())).toBe(false);
        // Showing much more than the original is not the same either.
        expect(same(effect({ appeared: ["a"] }), opened)).toBe(false);
        expect(same(becomes("true"), effect({ ...becomes("true"), appeared: ["a"] }))).toBe(false);
        expect(same(effect({ left: "/a" }), effect({ left: "/a" }))).toBe(true);
        expect(same(effect({ left: "/a" }), effect({ left: "/b" }))).toBe(false);
        expect(same(opened, effect({ left: "/a" }))).toBe(false);
        expect(same(opened, effect({ ...opened, found: false }))).toBe(false);
    });
    test("a state has to become the same, and an action without words has to look the same", () => {
        const alike = { same: 90, of: 100 };
        expect(sameEffect(becomes("true"), becomes("true"), alike)).toBe(true);
        expect(sameEffect(becomes("true"), becomes("false"), alike)).toBe(false);
        expect(sameEffect(becomes("true"), effect({ states: { expanded: "false" } }), alike)).toBe(false);
        // The copy says so already, so nothing has to change.
        expect(sameEffect(becomes("true"), effect({ states: { expanded: "true" } }), alike)).toBe(true);
        // A tab that is selected while another one stays highlighted.
        expect(sameEffect(becomes("true"), becomes("true"), { same: 4, of: 3303 })).toBe(false);
        expect(sameEffect(becomes("true"), becomes("true"), { same: 0, of: 0 })).toBe(true);
        // The look of a page that moves by itself says nothing.
        expect(sameEffect(becomes("true"), becomes("true"), null)).toBe(true);
    });
    test("only what changes around a control is a repaint", () => {
        const box = { x: 1, y: 0, width: 2, height: 1 };
        expect(repaintedAround(picture("wwwww"), picture("wrrwr"), box)).toBe(0.2);
        expect(repaintedAround(picture("wwwww"), picture("wrrww"), box)).toBe(0);
    });
});

describe("legibility", () => {
    const page = (words: string) => `export function Page() {
  return (
    <>
      <header><a href="/">Home</a><a href="/pricing">Pricing</a></header>
      <main className="p-6 tw-main [margin:3px] md:grid-cols-[1fr_2fr]"><p>${words}</p></main>
    </>
  )
}
`;
    const project = write("project", {
        "src/pages/home.tsx": page("Welcome"),
        "src/pages/pricing.tsx": page("What it costs"),
        "src/components/home/menu.tsx": `export const Menu = () => <nav><a href="/">Home</a></nav>\n`,
        "src/components/ui/button.tsx": `export const Button = () => <button className="[all:unset]" />\n`,
        "src/styles/recipes.css": ".tw-main { color: red; }\n",
        "src/routes/index.tsx": `export const Route = () => <div />\n`,
    });
    test("classes handed on or put together in code are counted, words elsewhere are not", () => {
        const root = write("classes-in-code", {
            "src/components/home/card.tsx": `export const Card = ({ className, isWide }) => (
  <a className={\`p-4 \${className} [margin:3px]\`} title="not a class">
    <Icon iconClassName2={isWide ? 'w-8' : "w-4"} label={\`p-9 \${className}\`} />
  </a>
)
`,
        });
        expect(measureLegibility(root).named).toEqual({ same: 3, of: 4 });
    });
    test("elements, classes, repeats and lines are counted in the files of the project", () => {
        const measured = measureLegibility(project);
        // A page has <header>, two links, <main> and <p>; the component <nav> and a link.
        expect(measured.elements).toEqual({ same: 2, of: 12 });
        expect(measured.named).toEqual({ same: 2, of: 9 });
        expect([measured.arbitrary, measured.recipes]).toEqual([5, 2]);
        expect(measured.repeated).toEqual([{ name: "<header>", files: ["pages/home.tsx", "pages/pricing.tsx"] }]);
        expect(measured.longest.lines).toBe(8);
    });
    test("a component written again is found without words of its own, and under another name", () => {
        const card = (look: string, more = "") =>
            `export const Card = ({ title, href }) => <a className="${look}" href={href}><h3>{title}</h3>${more}</a>\n`;
        const offer = (tag: string) =>
            `export const Offer = () => <${tag}><h2>Start now</h2><p>Free for a month</p><a href="/join" /></${tag}>\n`;
        const kit = `export const Kit = ({ title }) => <Card><Title>{title}</Title><Badge /><Button /></Card>\n`;
        const { repeated } = measureLegibility(
            write("again", {
                "src/components/home/card.tsx": card("p-4"),
                "src/components/pricing/card.tsx": card("p-6"),
                "src/components/about/card.tsx": card("p-6", "<img src={src} /><p>{text}</p>"),
                "src/components/home/offer.tsx": offer("section"),
                "src/components/pricing/banner.tsx": offer("aside"),
                // Neither says anything, so only their names could tell them apart.
                "src/components/home/plan.tsx": kit,
                "src/components/home/member.tsx": kit,
            }),
        );
        const files = repeated.map((group) => group.files.sort());
        expect(files.sort()).toEqual([
            ["components/home/card.tsx", "components/pricing/card.tsx"],
            ["components/home/offer.tsx", "components/pricing/banner.tsx"],
        ]);
    });
    test("a variant with a value in brackets does not make its utility arbitrary", () => {
        expect(utilityOf("min-[768px]:group-data-open/menu:p-6")).toBe("p-6");
        expect(utilityOf("hover:[background:url(a:b)]")).toBe("[background:url(a:b)]");
    });
});

describe("verdict", () => {
    const share = (same: number, of = 100) => ({ same, of });
    const view = (pixels: number, itself = 100, y = 0) => ({
        y,
        pixels: share(pixels),
        itself: { pixels: share(itself), textInPlace: share(100) },
        textShown: share(100),
        textInPlace: share(97),
        captured: null as Share | null,
    });
    const measured = (change: Partial<Measured> = {}): Measured => ({
        captured: 1,
        missing: [],
        looks: [
            {
                route: "/",
                width: 375,
                views: [view(99), view(91, 100, 800)],
                heights: { original: 1600, rebuilt: 1600 },
                links: share(9, 10),
                lost: [{ label: "Pricing", to: "/pricing", instead: ["/"] }],
                unjudged: 1,
                errors: [],
            },
        ],
        controls: [],
        tried: 4,
        source: {
            elements: share(95),
            named: share(92),
            arbitrary: 8,
            recipes: 0,
            repeated: [],
            longest: { file: "pages/home.tsx", lines: 300 },
        },
        ...change,
    });
    const find = (id: string, of: Measured) => checks(of).find((check) => check.id === id)!;
    const status = (id: string, of: Measured, gaps?: Parameters<typeof statusOf>[1]) => statusOf(find(id, of), gaps);

    test("one bad place on one page is a miss, however good the rest is", () => {
        expect(status("pixels", measured())).toBe("met");
        const [look] = measured().looks;
        const bad = measured({ looks: [look, { ...look, width: 768, views: [view(100), view(89, 100, 700)] }] });
        expect(status("pixels", bad)).toBe("missed");
        expect(find("pixels", bad).detail).toBe("/ at 768 px, 700 px down");
    });
    test("a scene that moves by itself counts for what a second visit to the original reaches", () => {
        const [look] = measured().looks;
        const at = (pixels: number, itself: number) =>
            measured({ looks: [{ ...look, views: [view(95), view(pixels, itself, 800)] }] });
        const [there, missing, noise] = [at(28, 30), at(12, 80), at(1, 24)];
        const where = "/ at 375 px, 800 px down";
        expect(find("pixels", there)).toMatchObject({ value: 93.3, detail: where });
        expect(find("pixels", missing)).toMatchObject({ value: 15, detail: where });
        expect(report("Copy", missing)).toContain("95 · 15");
        // Too little comes back to tell a good copy from a bad one.
        const left = { value: 95, detail: "/ at 375 px, 0 px down; 1 of 2 places not judged" };
        expect(find("pixels", noise)).toMatchObject(left);
        expect(report("Copy", noise)).toContain("95 · 1 (not judged)");
        // Its words are another matter.
        expect(find("text", noise)).toMatchObject({ value: 97, detail: "/ at 375 px, 0 px down" });
        const words = { ...view(100), textInPlace: share(48), itself: { pixels: share(100), textInPlace: share(50) } };
        expect(find("text", measured({ looks: [{ ...look, views: [words] }] })).value).toBe(96);
    });
    test("a place that the site showed differently when it was captured is not judged", () => {
        const [look] = measured().looks;
        const cards = { ...view(20), captured: share(40) };
        const rest = { ...view(93, 100, 800), captured: share(98) };
        const shuffled = measured({ looks: [{ ...look, views: [cards, rest] }] });
        expect(find("pixels", shuffled)).toMatchObject({
            value: 93,
            detail: "/ at 375 px, 800 px down; 1 of 2 places not judged",
        });
        expect(status("pixels", measured({ looks: [{ ...look, views: [cards] }] }))).toBe("missed");
    });
    test("the links of all pages count together, and a lost one is listed once", () => {
        const [look] = measured().looks;
        const wide = { ...look, width: 1440 };
        const about = { ...look, route: "/about", links: share(2, 10), lost: [] };
        expect(status("links", measured({ looks: [look, wide] }))).toBe("met");
        const all = measured({ looks: [look, wide, about] });
        expect(find("links", all)).toMatchObject({ value: 66.6, detail: "20 of 30; 3 not judged" });
        expect(report("Copy", all)).toContain("| / | 375, 1440 | Pricing | /pricing | / |");
        const none = { ...look, links: share(0, 0), lost: [] };
        expect(status("links", measured({ looks: [none] }))).toBe("met");
        expect(report("Copy", measured({ looks: [none] }))).not.toContain("Links that the copy lacks");
    });
    test("a captured page that the project lacks is a miss, with its reason", () => {
        const reason = "a segment with characters that cannot be a file name";
        const all = measured({ captured: 4, missing: [{ address: "https://shop.test/v1.2", reason }] });
        expect(find("pages", all)).toMatchObject({ value: 75, detail: "3 of 4" });
        expect(status("pages", all)).toBe("missed");
        expect(status("pages", measured())).toBe("met");
        expect(report("Copy", all)).toContain(`| https://shop.test/v1.2 | ${reason} |`);
    });
    test("nothing to measure is a miss", () => {
        expect(status("pixels", measured({ looks: [] }))).toBe("missed");
        // Four controls that change nothing on the original: did its scripts run at all?
        expect(status("controls", measured())).toBe("missed");
        expect(status("controls", measured({ tried: 0 }))).toBe("met");
    });
    test("a recorded miss passes until it gets worse", () => {
        const { source } = measured();
        const at = (same: number) => measured({ source: { ...source, elements: share(same) } });
        const gaps = { why: "not split into sections yet", values: { components: 50 } };
        expect(status("components", at(50))).toBe("missed");
        expect(status("components", at(50), gaps)).toBe("known");
        expect(status("components", at(49), gaps)).toBe("missed");
        expect(status("components", at(90), gaps)).toBe("met");
        expect(report("Copy", at(50), gaps)).toContain("Recorded misses: not split into sections yet");
    });
});

test("a capture answers for its own site and for other hosts, and for nothing else", () => {
    const stored = { sha256: "", content_type: "image/svg+xml" };
    const capture = write("capture", {
        "manifest.json": JSON.stringify({ source: "https://shop.test/start", pages: [] }),
        "site/.mochi-responses/index.json": JSON.stringify({
            schema_version: 1,
            responses: {
                "/icon.svg?v=2": { ...stored, file: "icon.svg" },
                "https://cdn.test/a.svg": { ...stored, file: "external/a.svg" },
            },
        }),
        "site/icon.svg": "own",
        "site/external/a.svg": "other",
    });
    const { answer } = readCapture(capture);
    expect(String(answer(new URL("https://shop.test/icon.svg?v=2"))?.body)).toBe("own");
    // The pages name the host that they answer from.
    expect(String(answer(new URL("https://www.shop.test/icon.svg?v=2"))?.body)).toBe("own");
    expect(String(answer(new URL("https://cdn.test/a.svg"))?.body)).toBe("other");
    expect(answer(new URL("https://shop.test/icon.svg"))).toBeNull();
    expect(answer(new URL("http://127.0.0.1:4000/icon.svg?v=2"))).toBeNull();
});

test("the texts and links of a captured page are those of the visit at that size", () => {
    const link = (parent: number | null, href: string, more: Record<string, string> = {}) => ({
        ...{ parent, kind: "element", tag: "a" },
        attributes: Object.entries({ href, ...more }).map(([name, value]) => ({ name, value })),
    });
    const capture = write("visits", {
        "manifest.json": JSON.stringify({
            source: "https://shop.test/",
            pages: [
                { url: "https://shop.test/caps/", source_evidence: ["pages/0-375x812.json"] },
                { url: "https://shop.test/", final_url: "https://shop.test/en", source_evidence: ["pages/0-375x812.json"] },
            ],
        }),
        "pages/0-375x812.json": JSON.stringify({
            nodes: [
                { parent: null, kind: "element", tag: "p", bounds: { x: 16, y: 120.4, width: 300, height: 24 } },
                { parent: 0, kind: "text", value: "Red \n" },
                { parent: 0, kind: "element", tag: "b", bounds: { x: 47.6, y: 120.4, width: 30, height: 24 } },
                { parent: 2, kind: "text", value: "only" },
                { parent: 0, kind: "text", value: " caps" },
                { parent: null, kind: "element", tag: "p", bounds: { x: 16, y: 900, width: 300, height: 24 } },
                { parent: 5, kind: "text", value: "$" },
                { parent: 5, kind: "text", value: "29" },
                { parent: 5, kind: "text", value: "/month" },
                link(5, "../about/", { "aria-label": "About us" }),
                { parent: 9, kind: "text", value: "Us" },
                link(5, "https://www.shop.test/#sizes"),
                { parent: 11, kind: "element", tag: "b" },
                { parent: 12, kind: "text", value: " All\n sizes" },
                link(5, "https://docs.test/a?b=1"),
                { parent: 14, kind: "element", tag: "img", attributes: [{ name: "alt", value: "Docs" }] },
            ],
        }),
    });
    const { captured, pages } = readCapture(capture);
    const { texts, links } = captured("/caps", { width: 375, height: 812 })!;
    expect(texts.slice(0, 3)).toEqual([
        { text: "Red caps", x: 16, y: 120 },
        { text: "only", x: 48, y: 120 },
        { text: "$29/month", x: 16, y: 900 },
    ]);
    expect(links).toEqual([
        { key: "aboutus", label: "About us", to: "/about" },
        // The start page redirects to /en.
        { key: "allsizes", label: "All sizes", to: "/en#sizes" },
        { key: "docs", label: "Docs", to: "https://docs.test/a?b=1" },
    ]);
    expect(captured("/caps", { width: 768, height: 1024 })).toBeUndefined();
    // The copy names a page after the address that answered.
    expect(captured("/en", { width: 375, height: 812 })!.texts).toHaveLength(5);
    expect(captured("/", { width: 375, height: 812 })).toBeUndefined();
    expect(pages.map(({ route, asked }) => [route, asked.pathname])).toEqual([["/caps", "/caps/"], ["/en", "/"]]);
});

test("a captured page is missing when no route of the project has its address", () => {
    const pages = ["/", "/blog", "/blog/", "/blog?page=2", "/v1.2", "/old"].map((path) => ({
        url: `https://shop.test${path}`,
        final_url: path === "/old" ? "https://shop.test/new" : undefined,
    }));
    const other = "https://docs.test/blog";
    const capture = write("pages", {
        "manifest.json": JSON.stringify({ source: "https://shop.test/", pages: [...pages, { url: other }] }),
        ".mochi/semantic/project.report.json": JSON.stringify({
            capture: "the folder",
            routes: ["/", "/blog", "/new"].map((path) => ({ plan: { path, url: `https://shop.test${path}` } })),
            skipped_routes: [
                { url: "https://shop.test/blog/", reason: "same path as /blog" },
                { url: "https://shop.test/blog?page=2", reason: "one route" },
                { url: other, reason: "another origin" },
            ],
        }),
    });
    expect(missingPages(projectReport(capture), readCapture(capture).pages)).toEqual([
        { address: "https://shop.test/blog?page=2", reason: "one route" },
        { address: "https://shop.test/v1.2", reason: "not said" },
        { address: other, reason: "another origin" },
    ]);
});

test("the command explains itself when its options make no sense", () => {
    const cli = join(import.meta.dir, "../src/duplication/cli.ts");
    const shop = ["--site", "https://shop.test/", "--out", join(scratch, "unused")];
    for (const [args, problem] of [
        [["--out", join(scratch, "unused")], "Name one of --site, --capture and --project."],
        [["--site", "https://shop.test/"], "Name a new folder with --out."],
        [["--site", "https://shop.test/", "--out", scratch], "exists already"],
        [["--sites", "https://shop.test/"], "--sites"],
        [[...shop, "--controls", "0"], '--controls is a number from 1 on, not "0".'],
        [[...shop, "--controls", "12O"], "--controls"],
        [[...shop, "--pages", ""], "--pages"],
        [[...shop, "--jobs", "-1"], "--jobs"],
        [[...shop, "--viewports", "375x812,1440"], "--viewports"],
    ] as const) {
        const { exitCode, stderr } = Bun.spawnSync([process.execPath, cli, ...args]);
        expect(exitCode).toBe(2);
        expect(stderr.toString()).toContain(problem);
        expect(stderr.toString()).toContain("--site <url or folder>");
    }
});

// Real Chromium over pages held in memory (no sockets), skipped where none can start.
// MOCHI_REQUIRE_BROWSER=1 turns that skip into a failure.
describe("in a browser", async () => {
    const markup = (open: string, moved = 0) => `<!doctype html><title>Shop</title>
<style>
  body { margin: 0; font: 16px/24px sans-serif; } section { height: 1400px; }
  .box { width: 200px; height: 100px; background: teal; margin-top: ${moved}px; }
  .menu { display: none; } .menu.open { display: block; }
  .tip b { opacity: 0; } .tip:hover b { opacity: 1; }
  .cut { height: 0; overflow: hidden; }
</style>
<section><div class="box">Teal</div>
<button aria-expanded="false" onclick="${open}">Menu</button>
<div class="menu">Products</div><div class="cut">Out of sight</div>
<button class="tip">Price <b>9.90</b></button>
<button onclick="location.href = '/next'">Next</button></section><p>The end</p>`;
    const works = "this.ariaExpanded = document.querySelector('.menu').classList.toggle('open')";
    const site = (origin: string, page: string): Site => ({
        origin,
        answer: (url) => ({ status: 200, contentType: "text/html", body: url.pathname === "/" ? page : "<p>Next</p>" }),
    });
    const original = site("http://original.test", markup(works));
    const copy = site("http://copy.test", markup(works));
    const worse = site("http://worse.test", markup("this.ariaExpanded = true", 30));
    const viewport = { width: 600, height: 700 };

    let browser: any;
    let reason = "";
    try {
        findChromium();
        browser = await launch(loadPlaywright());
    } catch (error) {
        reason = (error as Error).message.split("\n")[0];
        if (process.env.MOCHI_REQUIRE_BROWSER !== "1") console.warn(`duplication browser tests skipped: ${reason}`);
    }
    afterAll(() => browser?.close());
    const wanted = browser || process.env.MOCHI_REQUIRE_BROWSER === "1";
    /** The pages mostly wait, so these run at the same time. */
    const t = (name: string, run: () => Promise<void>) =>
        (wanted ? test.concurrent : test.skip)(name, () => (browser ? run() : Promise.reject(new Error(reason))), 120_000);

    t("what waits beside the page or in a closed box is not shown", async () => {
        const waiting = `<!doctype html><p>$<!-- -->29<!-- -->/month</p>
<details>Loose words<summary>Small print</summary><p>Every word</p></details>
<nav style="position: fixed; left: 100%; width: 300px">Slides in</nav>
<nav style="position: absolute; left: -300px; width: 200px">Slides in too</nav>
<div style="position: fixed; top: 100%">Comes up</div>
<p style="content-visibility: hidden">Skipped</p>
<div style="content-visibility: auto; contain-intrinsic-size: auto 100px; margin-top: 5000px"><p>Far down</p></div>`;
        const page = await OpenPage.open(browser, site("http://waiting.test", waiting), "/", viewport);
        const shown = (await page.texts(true)).map(({ text }) => text);
        await page.close();
        expect(shown).toEqual(["$29/month", "Small print", "Far down"]);
    });

    t("a link is known by its name and by where it leads", async () => {
        const page = await OpenPage.open(
            browser,
            {
                ...site(
                    "http://links.test",
                    `<!doctype html><base href="/shop/"><nav>
<a href="caps?colour=red#sizes">Red <b>caps</b></a> <a href="https://www.shop.test/about/">About</a>
<a href="/old">Moved</a> <a href="https://docs.test/a/">Docs</a> <a href="mailto:hi@shop.test">Write</a>
<a href="/"><img alt="Shop" src="data:," width="20" height="20"></a> <a href="/cart" aria-label="Cart">2</a>
<a href="javascript:void 0">Nowhere</a> <a>Nothing</a> <a href="/hidden" hidden>Hidden</a></nav>`,
                ),
                own: (url) => url.host === "www.shop.test",
                pages: [{ route: "/new", address: new URL("https://shop.test/new/"), asked: new URL("https://shop.test/old") }],
            },
            "/",
            viewport,
        );
        const links = (await page.links()).map(({ label, to }) => [label, to]);
        await page.close();
        expect(links).toEqual([
            ["Red caps", "/shop/caps?colour=red#sizes"],
            ["About", "/about"],
            ["Moved", "/new"],
            ["Docs", "https://docs.test/a/"],
            ["Write", "mailto:hi@shop.test"],
            ["Shop", "/"],
            ["Cart", "/cart"],
        ]);
    });

    t("a page that redirects is opened under the address that answered", async () => {
        const asked = { route: "/en", address: new URL("https://www.shop.test/en"), asked: new URL("https://shop.test/") };
        const stored = { ...site("http://stored.test", "<!doctype html><p>Hello</p>"), pages: [asked] };
        const page = await OpenPage.open(browser, stored, "/en", viewport);
        const shown = [page.address(), (await page.texts()).map(({ text }) => text)];
        await page.close();
        expect(shown).toEqual(["/en", ["Hello"]]);
    });

    t("a page believes that it is the time of the capture", async () => {
        const says = `<!doctype html><script>
class Day extends Date { said() { return this.toISOString().slice(0, 10) } }
const shown = [new Day().said(), new Date(Date.now()).toISOString().slice(0, 10), new Date(0).getTime(),
  new Date() instanceof Date, Date.UTC(2020, 0), new Date(Date()).getUTCFullYear()]
document.write("<p>" + shown.join(" ") + "</p>")</script>`;
        const captured = { ...site("http://days.test", says), capturedAt: Date.UTC(2024, 5, 15, 12) };
        const page = await OpenPage.open(browser, captured, "/", viewport);
        const shown = (await page.texts()).map(({ text }) => text);
        await page.close();
        expect(shown).toEqual(["2024-06-15 2024-06-15 0 true 1577836800000 2024"]);
    });

    t("a perfect copy matches from top to bottom, and a moved box is seen", async () => {
        const kept: string[] = [];
        // When it was captured the page had other words above, and the same last ones.
        const texts = [{ text: "The end", x: 0, y: 1416 }];
        const shuffled = { ...original, captured: () => ({ texts, links: [] }) };
        const [same, moved] = await Promise.all([
            comparePage(browser, shuffled, copy, "/", viewport, (name) => kept.push(name)),
            comparePage(browser, original, worse, "/", viewport, () => {}),
        ]);
        // The box and the buttons, then empty page, then the last words.
        expect(same.views.map((view) => percent(view.pixels))).toEqual([100, null, 100]);
        expect(same.views.map((view) => percent(view.textInPlace))).toEqual([100, null, 100]);
        expect(same.views.map((view) => percent(view.itself.pixels))).toEqual([100, null, 100]);
        // Of the words of the page, 7 of 24 characters; that is what the empty place goes by.
        expect(same.views.map((view) => percent(view.captured!))).toEqual([0, 29.1, 100]);
        expect(kept).toContain("at-0-rebuilt");
        const [top] = moved.views;
        expect([percent(top.itself.pixels), percent(top.itself.textInPlace)]).toEqual([100, 100]);
        expect(percent(top.pixels)!).toBeLessThan(80);
        expect([percent(top.textShown), percent(top.textInPlace)]).toEqual([100, 0]);
    });

    t("what moves by itself is seen at the same moment, however long the scrolling takes", async () => {
        // One box moves from the start, and one from when the page is scrolled half way.
        const boxes = (late: number) => `<!doctype html>
<style>body { margin: 0; height: 2800px } i { position: absolute; left: 0; width: 200px; height: 100px; background: teal }</style>
<i style="top: 100px"></i><i style="top: 2300px"></i><script>
const begun = [0], move = (now) => {
    if (scrollY > 1000) begun[1] ??= now;
    document.querySelectorAll("i").forEach((box, i) => {
        const time = begun[i] === undefined ? 0 : now - begun[i] - ${late};
        box.style.left = Math.max(0, time) / 25 + "px";
    });
    requestAnimationFrame(move);
};
requestAnimationFrame(move)</script>`;
        // Every turn of the wheel takes a while to arrive.
        const smooth = `<script>let goal = 0;
addEventListener("wheel", (e) => { e.preventDefault(); goal = Math.max(0, Math.min(2100, goal + e.deltaY)) }, { passive: false });
const glide = () => {
    if (Math.abs(goal - scrollY) > 1) scrollTo({ top: scrollY + Math.sign(goal - scrollY) * Math.min(20, Math.abs(goal - scrollY)), behavior: "instant" });
    requestAnimationFrame(glide);
};
glide()</script>`;
        const look = (late: number) =>
            comparePage(browser, site("http://one.test", boxes(0) + smooth), site("http://other.test", boxes(late)), "/", viewport, () => {});
        const [same, behind] = [await look(0), await look(1500)];
        const shares = ({ views }: typeof same) => [views[0], views.at(-1)!].map(({ pixels }) => percent(pixels)!);
        for (const share of shares(same)) expect(share).toBeGreaterThan(95);
        for (const share of shares(behind)) expect(share).toBeLessThan(65);
        for (const { itself } of same.views) expect(percent(itself.pixels) ?? 100).toBeGreaterThan(95);
    });

    t("a page that follows another is where that was at every frame, and hears of it then", async () => {
        const page = await browser.newPage();
        try {
            await page.addInitScript(installClock);
            await page.route("**/*", (route: any) => route.fulfill({ contentType: "text/html", body: '<body style="height: 9000px">' }));
            await page.goto("http://one.test/");
            const seen = await page.evaluate(async () => {
                const { mochiClock: clock } = globalThis as unknown as { mochiClock: FrameClock };
                const from = await clock.hold(clock.frame() + 2);
                const [places, heard]: number[][][] = [[], []];
                addEventListener("scroll", () => requestAnimationFrame(() => heard.push([clock.frame() - from, scrollY])));
                const look = () => {
                    places.push([clock.frame() - from, scrollY]);
                    requestAnimationFrame(look);
                };
                requestAnimationFrame(look);
                clock.follow([[3, 100], [4, 200], [6, 300]]);
                clock.goOn();
                await clock.hold(from + 8);
                return { places: places.slice(0, 7), heard };
            });
            expect(seen.places).toEqual([[1, 0], [2, 0], [3, 100], [4, 200], [5, 200], [6, 300], [7, 300]]);
            expect(seen.heard).toEqual([[3, 100], [4, 200], [6, 300]]);
        } finally {
            await page.close();
        }
    });

    t("a list beside the page is scrolled by the wheel on both sites", async () => {
        const items = Array.from({ length: 80 }, (_, i) => `<p>Item ${i}</p>`).join("");
        const list = `<!doctype html><style>* { margin: 0; font: 16px/24px sans-serif }</style>
<nav style="position: fixed; top: 0; width: 200px; height: 700px; overflow: auto">${items}</nav>
<main style="height: 2000px; margin-left: 200px">The page</main>`;
        const look = await comparePage(browser, site("http://one.test", list), site("http://other.test", list), "/", viewport, () => {});
        expect(look.views.map(({ y, pixels, textInPlace }) => [y, percent(pixels), percent(textInPlace)])).toEqual([
            [0, 100, 100],
            [650, 100, 100],
            [1300, 100, 100],
        ]);
    });

    t("both pages stand at the same height, down to the bottom of the longer one", async () => {
        // 900 px high in a viewport of 700.
        const words = `<!doctype html><style>* { margin: 0; font: 16px/24px sans-serif }</style>
<p style="padding: 820px 0 56px">The end</p>`;
        // A smooth scroller that stops a pixel short.
        const short = `<script>addEventListener("wheel", (e) => {
            e.preventDefault();
            scrollBy({ top: e.deltaY - Math.sign(e.deltaY), behavior: "instant" });
        }, { passive: false })</script>`;
        const more = `<div style="height: 1000px; background: teal"></div>`;
        const grows = `<script>addEventListener("scroll", () => {
            document.body.insertAdjacentHTML("afterend", \`${more}\`);
        }, { once: true })</script>`;
        const look = (one: string, other: string) =>
            comparePage(browser, site("http://one.test", one), site("http://other.test", other), "/", viewport, () => {});
        const looks = await Promise.all([
            look(words, words + short),
            look(words, words + more),
            look(words + grows, words),
            look(words + more, words),
        ]);
        const shares = looks.map(({ views }) => views.map(({ y, pixels }) => [y, percent(pixels)]));
        expect(shares).toEqual([
            [[0, null], [200, 100]],
            [[0, null], [200, 100], [1200, 0]],
            [[0, null], [200, 100], [1200, 0]],
            // The box fills 400 of these 700 lines on the original and none on the copy.
            [[0, null], [600, 42.8], [1200, 0]],
        ]);
        expect(looks[2].heights).toEqual({ original: 1900, rebuilt: 900 });
    });

    t("a switch says whether it is on, as a checkbox and as a button", async () => {
        const switches = `<!doctype html><input type="checkbox" role="switch" aria-checked="false" aria-label="One">
<button role="switch" aria-checked="false" aria-label="Two" onclick="this.ariaChecked = true"></button>`;
        const page = await OpenPage.open(browser, site("http://switches.test", switches), "/", viewport);
        const checked: string[] = [];
        for (const control of await page.controls()) {
            const element = await page.control(control);
            await element.click();
            checked.push((await page.states(element)).checked);
        }
        await page.close();
        expect(checked).toEqual(["true", "true"]);
    });

    t("controls are operated, and one that opens nothing is seen", async () => {
        const [same, broken] = await Promise.all(
            [copy, worse].map((other) => compareControls(browser, original, other, "/", viewport, 9, () => {})),
        );
        expect(same.tried).toBe(3);
        const seen = same.results.map(({ control, action, original }) => [
            control,
            action,
            original.appeared,
            original.left,
        ]);
        expect(seen).toEqual([
            ["Menu", "click", ["Products"], null],
            ["Price 9.90", "hover", ["9.90"], null],
            ["Next", "click", [], "/next"],
        ]);
        expect(same.results.map((result) => result.same)).toEqual([true, true, true]);
        expect(broken.results.map((result) => result.same)).toEqual([false, true, true]);
    });

    t("a control without words counts by what it repaints, and leaves nothing for the next one", async () => {
        const page = (up: string) => `<!doctype html><title>Shop</title><style>
  body { margin: 0; height: 2000px; } .dark { background: #222; } header { height: 100px; background: teal; }
  #search { position: fixed; inset: 0; background: navy; } .up { position: absolute; top: 1900px; }</style>
<header><button onclick="document.body.className = 'dark'">Dark</button>
<button onclick="search.hidden = false">Search</button></header>
<div id="search" hidden></div><button class="up" onclick="${up}">Up</button>`;
        const { tried, results } = await compareControls(
            ...[browser, site("http://shop.test", page("window.scrollTo(0, 0)")), site("http://other.test", page(""))],
            ...(["/", viewport, 9, () => {}] as const),
        );
        expect(tried).toBe(3);
        expect(results.map(({ control, action, original, same }) => [control, action, original.repainted, same])).toEqual([
            ["Dark", "click", true, true],
            ["Search", "click", true, true],
            ["Up", "click", true, false],
        ]);
    });

    t("a miss is still one when the original remembers the first try", async () => {
        const page = (close: string) => `<!doctype html><div id="bar">We use cookies <button onclick="${close}">OK</button>
</div><script>if (localStorage.closed) bar.remove()</script>`;
        const original = site("http://shop.test", page("localStorage.closed = 1; bar.remove()"));
        const dead = site("http://other.test", page(""));
        const { results } = await compareControls(browser, original, dead, "/", viewport, 9, () => {});
        expect(results.map(({ original, same }) => [original.gone, same])).toEqual([[["We use cookies", "OK"], false]]);
    });

    t("a control that leads to another site or opens a tab is stopped there, and compared", async () => {
        const page = (login: string, pay: string) => `<!doctype html><title>Shop</title>
<a role="button" href="${login}">Log in</a> <button onclick="window.open('${pay}')">Pay</button>
<a role="button" href="https://docs.test/a?b=1" target="_blank" rel="noopener">Docs</a>`;
        const shop = site("http://shop.test", page("https://app.test/login", "https://pay.test/"));
        const [same, astray] = await Promise.all(
            [page("https://app.test/login", "https://pay.test/"), page("/", "https://app.test/")].map((other) =>
                compareControls(browser, shop, site("http://other.test", other), "/", viewport, 9, () => {}),
            ),
        );
        expect(same.results.map(({ original, same }) => [original.left, same])).toEqual([
            ["https://app.test/login", true],
            ["https://pay.test/ in a new tab", true],
            ["https://docs.test/a?b=1 in a new tab", true],
        ]);
        expect(astray.results.map(({ rebuilt, same }) => [rebuilt.left, same])).toEqual([
            [null, false],
            ["https://app.test/ in a new tab", false],
            ["https://docs.test/a?b=1 in a new tab", true],
        ]);
    });
});
