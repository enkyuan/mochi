// Is the copy good enough? The targets, what was measured against them, and the report.
import type { ControlResult } from "./controls";
import type { Legibility } from "./legibility";
import { percent, sum, type LostLink, type PageLook, type Share, type View } from "./look";
import type { MissingPage } from "./stages";

export interface Measured {
    /** How many pages the capture has, and those that the project has no route for. */
    captured: number;
    missing: MissingPage[];
    looks: PageLook[];
    /** The hovers and clicks that change the original. */
    controls: ControlResult[];
    /** How many controls were tried. */
    tried: number;
    source: Legibility;
}

const TARGET = {
    pages: 100,
    pixels: 90,
    text: 95,
    controls: 90,
    links: 90,
    components: 90,
    classes: 90,
    repeated: 0,
    lines: 300,
};
export type CheckId = keyof typeof TARGET;
export interface Check {
    id: CheckId;
    what: string;
    target: number;
    /** `least`: the value must reach the target. `most`: it must not pass it. */
    limit: "least" | "most";
    unit: "%" | "";
    /** `null` when there was nothing to measure, which never counts as met. */
    value: number | null;
    detail: string;
}

/** Misses that are known: a check passes with one as long as it is no worse than recorded here. */
export interface KnownGaps {
    why: string;
    values: Partial<Record<CheckId, number>>;
}
export type Status = "met" | "known" | "missed";

/** Where less of the original comes back on a second visit, in percent, nothing tells a good copy. */
const RECOGNISABLE = 25;

/**
 * What a place counts for: what the copy reaches there, of what a second visit to the original
 * does. A scene that moves by itself never matches in full, but one that is missing matches less.
 */
function worth(view: View, what: keyof View["itself"]) {
    const [value, again] = [percent(view[what]), percent(view.itself[what]) ?? 100];
    // The copy was made from what the visit saw, which the files of the capture may not show.
    const asCaptured = view.captured && percent(view.captured);
    const judged = again >= RECOGNISABLE && (asCaptured ?? 100) >= TARGET.pixels;
    if (value === null || !judged) return { value, judged };
    return { value: Math.min(100, Math.floor((1000 * value) / again) / 10), judged };
}

/** The place that counts for least, over every page and width. */
function worst(pages: PageLook[], what: keyof View["itself"]) {
    const places = pages.flatMap(({ route, width, views }) =>
        views.map((view) => ({ ...worth(view, what), where: `${route} at ${width} px, ${view.y} px down` })),
    );
    const judged = places.filter((place) => place.judged);
    const measured = judged.flatMap(({ value, where }) => (value === null ? [] : [{ value, where }]));
    const { value, where } = measured.sort((a, b) => a.value - b.value)[0] ?? { value: null, where: "no page" };
    const left = places.length - judged.length;
    return { value, detail: left ? `${where}; ${left} of ${places.length} places not judged` : where };
}

export function checks({ captured, missing, looks, controls, tried, source }: Measured): Check[] {
    const pages = { same: captured - missing.length, of: captured };
    const same = controls.filter((result) => result.same).length;
    const links = sum(looks.map((page) => page.links));
    const unjudged = looks.reduce((n, page) => n + page.unjudged, 0);
    const again = source.repeated.map((group) => `${group.name} in ${group.files.length} files`);
    const least = { limit: "least", unit: "%" } as const;
    const most = { limit: "most", unit: "" } as const;
    return [
        {
            ...least,
            id: "pages",
            what: "Captured pages in the project",
            target: TARGET.pages,
            value: percent(pages),
            detail: `${pages.same} of ${pages.of}`,
        },
        {
            ...least,
            id: "pixels",
            what: "Matching pixels in the worst place",
            target: TARGET.pixels,
            ...worst(looks, "pixels"),
        },
        {
            ...least,
            id: "text",
            what: "Text where it belongs in the worst place",
            target: TARGET.text,
            ...worst(looks, "textInPlace"),
        },
        {
            ...least,
            id: "controls",
            what: "Hovers and clicks that do the same",
            target: TARGET.controls,
            // Pages without controls have nothing to do; controls that do nothing need a look.
            value: tried ? percent({ same, of: controls.length }) : 100,
            detail: tried ? `${same} of ${controls.length}, from ${tried} controls` : "these pages have no controls",
        },
        {
            ...least,
            id: "links",
            what: "Links that lead to the same place",
            target: TARGET.links,
            value: links.of ? percent(links) : 100,
            detail:
                (links.of ? `${links.same} of ${links.of}` : "these pages have no links") +
                (unjudged ? `; ${unjudged} not judged` : ""),
        },
        {
            ...least,
            id: "components",
            what: "Elements in named components",
            target: TARGET.components,
            value: percent(source.elements),
            detail: `${source.elements.same} of ${source.elements.of}`,
        },
        {
            ...least,
            id: "classes",
            what: "Classes that are utilities with named values",
            target: TARGET.classes,
            value: percent(source.named),
            detail: `${source.named.of} classes, ${source.arbitrary} with a value in brackets, ${source.recipes} from a stylesheet`,
        },
        {
            ...most,
            id: "repeated",
            what: "Headers, footers and components written again",
            target: TARGET.repeated,
            value: source.repeated.reduce((sum, group) => sum + group.files.length - 1, 0),
            detail: again.join(", ") || "none",
        },
        {
            ...most,
            id: "lines",
            what: "Lines of the longest component or page",
            target: TARGET.lines,
            value: source.longest.lines,
            detail: source.longest.file,
        },
    ];
}

export function statusOf(check: Check, gaps?: KnownGaps): Status {
    const reaches = (limit: number) =>
        check.value !== null && (check.limit === "least" ? check.value >= limit : check.value <= limit);
    if (reaches(check.target)) return "met";
    const known = gaps?.values[check.id];
    return known !== undefined && reaches(known) ? "known" : "missed";
}

const table = (head: string[], rows: (string | number)[][]) =>
    [head, head.map(() => "---"), ...rows]
        .map((row) => `| ${row.map((cell) => String(cell).replaceAll("|", "\\|")).join(" | ")} |`)
        .join("\n");
const shown = (value: number | null, unit = "%") => (value === null ? "nothing to measure" : `${value}${unit}`);

function changeOf({ found, left, appeared, gone, changed, states, repainted }: ControlResult["original"]) {
    if (!found) return "no such control";
    if (left !== null) return `goes to ${left}`;
    const parts = [
        appeared.length && `shows ${appeared.length}`,
        gone.length && `hides ${gone.length}`,
        ...changed.map((name) => `${name}: ${states[name]}`),
        repainted && "repaints the page",
    ].filter(Boolean);
    return parts.join(", ") || "nothing";
}

/** The links that the copy lacks, each with the widths at which the original shows it. */
function lostLinks(looks: PageLook[]) {
    const rows = new Map<string, { route: string; link: LostLink; widths: Set<number> }>();
    for (const { route, width, lost } of looks)
        for (const link of lost) {
            const id = JSON.stringify([route, link]);
            rows.set(id, rows.get(id) ?? { route, link, widths: new Set() });
            rows.get(id)!.widths.add(width);
        }
    return [...rows.values()].map(({ route, link: { label, to, instead }, widths }) => [
        ...[route, [...widths].join(", "), label, to],
        instead.join(", ") || "no such link",
    ]);
}

export function report(title: string, measured: Measured, gaps?: KnownGaps): string {
    const words = { met: "met", known: "missed, no worse than recorded", missed: "**missed**" };
    const all = checks(measured);
    const lines = [
        `# ${title}`,
        "",
        table(
            ["Check", "Target", "Measured", "", "Detail"],
            all.map((check) => [
                check.what,
                `at ${check.limit} ${check.target}${check.unit}`,
                shown(check.value, check.unit),
                words[statusOf(check, gaps)],
                check.detail,
            ]),
        ),
    ];
    if (gaps && all.some((check) => statusOf(check, gaps) === "known"))
        lines.push("", `Recorded misses: ${gaps.why}`);
    if (measured.missing.length)
        lines.push(
            ...["", "## Captured pages that the project lacks", ""],
            table(["Page", "Why"], measured.missing.map(({ address, reason }) => [address, reason])),
        );
    lines.push(
        "",
        "## Pages",
        "",
        "Matching pixels leave out empty background. *Itself* is the original against a second visit to",
        "it: each place counts for what the copy reaches there, of what that visit does. *As captured*",
        "is the original against the texts of the visit that the copy was made from: a place that does",
        "not match them is not judged.",
        "",
        table(
            [
                ...["Page", "Width", "Matching pixels", "In each place", "Text in place", "Text shown"],
                ...["Height", "Itself", "As captured"],
            ],
            measured.looks.map(({ route, width, views, heights }) => {
                const over = (share: (view: View) => Share) => shown(percent(sum(views.map(share))));
                const place = (view: View) => {
                    const { value, judged } = worth(view, "pixels");
                    return `${value ?? "–"}${judged ? "" : " (not judged)"}`;
                };
                return [
                    route,
                    width,
                    over((view) => view.pixels),
                    views.map(place).join(" · "),
                    over((view) => view.textInPlace),
                    over((view) => view.textShown),
                    `${heights.rebuilt} for ${heights.original}`,
                    over((view) => view.itself.pixels),
                    views.some((view) => view.captured) ? over((view) => view.captured ?? { same: 0, of: 0 }) : "–",
                ];
            }),
        ),
        ...measured.looks.flatMap(({ route, width, errors }) =>
            errors.map((error) => `\nThe rebuilt ${route} raises an error at ${width} px: \`${error}\``),
        ),
    );
    const lost = lostLinks(measured.looks);
    if (lost.length)
        lines.push(
            ...["", "## Links that the copy lacks", ""],
            table(["Page", "Widths", "Link", "Original", "Rebuilt"], lost),
        );
    lines.push(
        "",
        "## Hovers and clicks that change the original",
        "",
        "What each one shows and hides is counted in pieces of text.",
        "",
        table(
            ["Page", "Width", "Control", "Action", "Original", "Rebuilt", "Same", "Alike after it"],
            measured.controls.map((result) => [
                result.route,
                result.width,
                `${result.control} (${result.role})`,
                result.action,
                changeOf(result.original),
                changeOf(result.rebuilt),
                result.same ? "yes" : "**no**",
                shown(percent(result.look)),
            ]),
        ),
        "",
    );
    return lines.join("\n");
}
