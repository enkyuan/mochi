// How close is a rebuilt site to its original, and how legible is its source? (docs/duplication.md)
//
//   bun benchmarks/src/duplication/cli.ts --site <url or folder> --out <new folder>
//       clone the site, rebuild it, type-check and build the project, compare it with the original
//   bun benchmarks/src/duplication/cli.ts --capture <folder> --out <new folder>
//       the same from a capture (`mochi clone --source-evidence`)
//   bun benchmarks/src/duplication/cli.ts --project <folder> --out <new folder>
//       only compare a project that is already built
//
// Exit 0 when every target is met or a miss is no worse than `--known-gaps` records, 1 when not,
// 2 when the options make no sense.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { PNG } from "pngjs";
import { launch, loadPlaywright } from "../parity/driver";
import { compareControls } from "./controls";
import { measureLegibility } from "./legibility";
import { comparePage } from "./look";
import { readCapture, type Keep, type Site, type Viewport } from "./page";
import { missingPages, projectReport, Stages } from "./stages";
import { checks, report, statusOf, type KnownGaps, type Measured } from "./verdict";

function usage(problem: string): never {
    const source = readFileSync(import.meta.path, "utf8");
    console.error(`${problem}\n\n${source.slice(0, source.indexOf("\nimport"))}`);
    process.exit(2);
}

function readOptions() {
    const text = { type: "string" } as const;
    const options = {
        site: text,
        /** Where to start on a folder of files. */
        start: { ...text, default: "/" },
        capture: text,
        project: text,
        out: { ...text, default: "" },
        pages: { ...text, default: "3" },
        viewports: { ...text, default: "375x812,768x1024,1440x900" },
        /** Different controls to try per page. */
        controls: { ...text, default: "12" },
        "known-gaps": text,
        mochi: { ...text, default: "mochi" },
        /** Comparisons at the same time. Pages that draw all the time need fewer. */
        jobs: { ...text, default: String(availableParallelism()) },
    };
    try {
        const { values } = parseArgs({ options });
        const { site, capture, project, out } = values;
        if ([site, capture, project].filter(Boolean).length !== 1)
            usage("Name one of --site, --capture and --project.");
        if (!out) usage("Name a new folder with --out.");
        if (existsSync(out)) usage(`${out} exists already; name a new folder with --out.`);
        const { pages, controls, jobs, viewports } = values;
        for (const [name, value] of Object.entries({ pages, controls, jobs }))
            if (!/^[1-9]\d*$/.test(value)) usage(`--${name} is a number from 1 on, not "${value}".`);
        if (!viewports.split(",").every((size) => /^[1-9]\d*x[1-9]\d*$/.test(size)))
            usage(`--viewports is a list of sizes such as 375x812,1440x900, not "${viewports}".`);
        return { ...values, out: resolve(out) };
    } catch (error) {
        return usage((error as Error).message);
    }
}
const options = readOptions();

/** Compare the two sites: every route of the project, at every size. */
async function compare(original: Site, rebuilt: Site, routes: string[], pictures: string) {
    const viewports = options.viewports.split(",").map((size): Viewport => {
        const [width, height] = size.split("x").map(Number);
        return { width, height };
    });
    const ends = [...new Set([viewports[0], viewports.at(-1)!])];
    const measured: Pick<Measured, "looks" | "controls" | "tried"> = { looks: [], controls: [], tried: 0 };
    const browser = await launch(loadPlaywright());
    const keep = (route: string, { width }: Viewport): Keep => {
        const page = route === "/" ? "home" : route.slice(1).replace(/[^\w-]+/g, "-");
        return (name, picture) =>
            writeFileSync(join(pictures, `${page}-${width}-${name}.png`), PNG.sync.write(picture));
    };
    const most = Number(options.controls);
    // Controls take longest, so they start first.
    const jobs = [
        ...routes.flatMap((route) =>
            ends.map((viewport) => async () => {
                const kept = keep(route, viewport);
                const { tried, results } = await compareControls(
                    browser,
                    original,
                    rebuilt,
                    route,
                    viewport,
                    most,
                    kept,
                );
                measured.tried += tried;
                measured.controls.push(...results);
            }),
        ),
        ...routes.flatMap((route) =>
            viewports.map((viewport) => async () => {
                const kept = keep(route, viewport);
                measured.looks.push(await comparePage(browser, original, rebuilt, route, viewport, kept));
            }),
        ),
    ];
    const worker = async () => {
        for (let job = jobs.shift(); job; job = jobs.shift()) await job();
    };
    await Promise.all(Array.from({ length: Number(options.jobs) }, worker));
    await browser.close();
    const order = (a: { route: string; width: number }, b: typeof a) =>
        routes.indexOf(a.route) - routes.indexOf(b.route) || a.width - b.width;
    measured.looks.sort(order);
    measured.controls.sort(order);
    return measured;
}

async function main() {
    const { out } = options;
    const pictures = join(out, "pictures");
    mkdirSync(pictures, { recursive: true });
    const gaps: KnownGaps | undefined =
        options["known-gaps"] && JSON.parse(readFileSync(options["known-gaps"], "utf8"));
    const stages = new Stages(out, options.mochi);
    try {
        let { capture, project } = options;
        // A folder can be compared with itself, which shows what its capture misses too.
        let folder: string | undefined;
        if (options.site) {
            if (!/^https?:/.test(options.site)) folder = await stages.serveFiles(options.site);
            const start = folder ? folder + options.start : options.site;
            capture = stages.clone(start, options.pages, options.viewports);
        }
        if (capture) {
            project = stages.rebuild(capture);
            stages.build(project);
        }
        const made = projectReport(project!);
        capture ??= made.capture;
        const recorded = readCapture(capture);
        const original: Site = folder
            ? {
                  ...recorded,
                  origin: folder,
                  answer: (url) => (url.origin === folder ? null : recorded.answer(url)),
                  captured: undefined,
              }
            : { ...recorded, origin: await stages.serveFiles(capture) };
        const { own, capturedAt } = recorded;
        const rebuilt: Site = { origin: await stages.serveProject(project!), own, capturedAt };
        const started = Date.now();
        const routes = made.routes.map(({ plan }) => plan.path);
        const measured: Measured = {
            captured: recorded.pages.length,
            missing: missingPages(made, recorded.pages),
            ...(await compare(original, rebuilt, routes, pictures)),
            source: measureLegibility(project!),
        };
        console.log(`compare: ${((Date.now() - started) / 1000).toFixed(1)} s`);
        const results = checks(measured).map((check) => ({ ...check, status: statusOf(check, gaps) }));
        const text = report(`How close is the copy of ${options.site ?? capture}?`, measured, gaps);
        writeFileSync(join(out, "report.md"), text);
        writeFileSync(join(out, "report.json"), JSON.stringify({ checks: results, ...measured }, null, 1));
        console.log(`\n${text}`);
        return results.some((check) => check.status === "missed") ? 1 : 0;
    } finally {
        stages.stop();
    }
}
process.exit(await main());
