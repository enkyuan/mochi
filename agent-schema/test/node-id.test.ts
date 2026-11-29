// Node-id invariants on the committed fixture pairs (benchmarks/fixtures/agent/pages/stability).
// The fixtures are synthetic pages that the generate.ts there writes as capture evidence and runs
// through `mochi semantic --page-model` (built at feat/page-model 6775eae), so roles and names are
// what aria.rs computes; `generate.ts --check` rebuilds them byte for byte. `base` is a shop page:
// `shifted` adds indentation text nodes and a role-less wrapper and reverses the attribute keys
// (Rust writes them sorted); `rename` renames one nav link; `insert-subtree` adds a section to
// main; `insert-landmark` adds a nav before the header's nav. `names` nests content names (a
// heading wrapping a link, a link wrapping a heading, icon buttons named by their image's alt);
// `names-rename` renames the two nested texts and `names-insert` adds an icon button first.
// Every element there carries `data-fixture=<key>`, which no candidate reads, so a node can be
// paired across variants and "which ids changed" is a set of keys.
import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { stabilityReport } from "../scripts/node-id-stability";
import { NODE_ID_CANDIDATE, NODE_ID_CANDIDATES, deriveNodeIds, isGeneratedDomId, landmarkInsertMoves, normalizeName } from "../src/node-id";
import type { NodeIdCandidate, NodeIdReport } from "../src/node-id";
import { PageModel } from "../src/page-model";
import type { PageModel as Model } from "../src/page-model";
import { NodeId } from "../src/primitives";
import { readJson, root } from "./helpers";

const stabilityDir = join(root, "..", "benchmarks", "fixtures", "agent", "pages", "stability");
const load = (name: string): Model => PageModel.parse(readJson(join(stabilityDir, `${name}.page-model.json`)));
const ROUTE = "https://shop.example.test/";

/** fixture key -> id, for every node that got an id. */
function idsByKey(model: Model, report: NodeIdReport): Map<string, string> {
    const keyOf = new Map<number, string>();
    for (const n of model.nodes) if (n.kind === "element" && n.attrs["data-fixture"]) keyOf.set(n.id, n.attrs["data-fixture"]);
    const out = new Map<string, string>();
    for (const d of report.nodes) {
        const key = keyOf.get(d.node);
        if (key === undefined) throw new Error(`node ${d.node} has an id but no fixture key`);
        out.set(key, d.id);
    }
    return out;
}

const derive = (name: string, c: NodeIdCandidate) => {
    const model = load(name);
    const report = deriveNodeIds(model, ROUTE, c);
    return { model, report, ids: idsByKey(model, report) };
};

/** A copy of `model` with `attrs` added to the elements with these fixture keys. */
function withAttrs(model: Model, attrs: Record<string, Record<string, string>>): Model {
    const m = structuredClone(model);
    for (const n of m.nodes) {
        const add = n.kind === "element" ? attrs[n.attrs["data-fixture"] ?? ""] : undefined;
        if (n.kind === "element" && add) Object.assign(n.attrs, add);
    }
    return m;
}

/** A copy of `model` with `nodes` spliced in after the element with fixture key `after`; they get its id as parent. */
function insertAfter(model: Model, after: string, nodes: (parent: number) => Model["nodes"]): Model {
    const m = structuredClone(model);
    const at = m.nodes.findIndex((n) => n.kind === "element" && n.attrs["data-fixture"] === after);
    m.nodes.splice(at + 1, 0, ...nodes(m.nodes[at]!.id));
    return m;
}

const element = { kind: "element", tag: "div", attrs: {}, style: {}, bounds: null, role: null, role_source: null, name: null, name_source: null } as const;

/** A card inserted first in the featured region, named as aria.rs names the others (ids from 1000). */
const mugCard =
    (attrs: { article?: Record<string, string>; button?: Record<string, string> } = {}) =>
    (region: number): Model["nodes"] => [
        { ...element, id: 1000, parent: region, tag: "article", attrs: { "data-fixture": "card-mug", ...attrs.article }, role: "article", role_source: "implicit" },
        { ...element, id: 1001, parent: 1000, tag: "a", attrs: { "data-fixture": "card-mug-more", href: "/p/mug" }, role: "link", role_source: "implicit", name: "Learn more", name_source: "content" },
        { kind: "text", id: 1002, parent: 1001, text: "Learn more" },
        { ...element, id: 1003, parent: 1000, tag: "button", attrs: { "data-fixture": "card-mug-add", type: "button", ...attrs.button }, role: "button", role_source: "implicit", name: "Add to cart", name_source: "content" },
        { kind: "text", id: 1004, parent: 1003, text: "Add to cart" },
    ];

/** Keys present in both whose id differs. */
function changed(before: Map<string, string>, after: Map<string, string>): string[] {
    return [...before].filter(([k, id]) => after.has(k) && after.get(k) !== id).map(([k]) => k).sort();
}

const BASE_KEYS = 28;

describe.each([...NODE_ID_CANDIDATES])("candidate %s", (c) => {
    const base = derive("base", c);

    test("ids have the wire shape and the base page has the expected nodes", () => {
        expect(base.ids.size).toBe(BASE_KEYS);
        for (const id of base.ids.values()) expect(NodeId.safeParse(id).success).toBe(true);
    });

    test("(1) shifted capture indices (whitespace nodes, a role-less wrapper, attribute order) give equal ids", () => {
        const shifted = derive("shifted", c);
        expect(shifted.model.nodes.length).toBeGreaterThan(base.model.nodes.length);
        expect(shifted.ids).toEqual(base.ids);
    });

    test("(2) renaming one control changes exactly one id, even inside a listitem named from content", () => {
        expect(changed(base.ids, derive("rename", c).ids)).toEqual(["nav-pricing"]);
    });

    test("(3) inserting a subtree inside a landmark changes zero existing ids and reuses none", () => {
        const after = derive("insert-subtree", c);
        expect(after.ids.size).toBeGreaterThan(base.ids.size);
        expect(changed(base.ids, after.ids)).toEqual([]);
        const old = new Set(base.ids.values());
        const added = [...after.ids].filter(([k]) => !base.ids.has(k));
        expect(added.length).toBe(after.ids.size - base.ids.size);
        expect(added.filter(([, id]) => old.has(id))).toEqual([]);
    });

    test("(4) inserting a sibling landmark changes exactly the ids the report predicts", () => {
        const after = derive("insert-landmark", c);
        const predicted = landmarkInsertMoves(base.report, [["banner", 0]], "navigation", 0);
        const keyOfId = new Map([...base.ids].map(([k, id]) => [id, k]));
        const predictedKeys = [...predicted].map((id) => keyOfId.get(id)!).sort();
        expect(predictedKeys).toEqual(["nav", "nav-about", "nav-li-about", "nav-li-pricing", "nav-li-shop", "nav-list", "nav-pricing", "nav-shop"]);
        expect(changed(base.ids, after.ids)).toEqual(predictedKeys);
        // Known limit, not remapped (docs/AGENT_SURFACE.md "Stable ids under redesigns"): the new
        // landmark takes the moved one's place, so its unnamed nodes take the moved ids.
        const reused = [...after.ids].filter(([k, id]) => !base.ids.has(k) && keyOfId.has(id)).map(([, id]) => keyOfId.get(id));
        expect(reused.sort()).toEqual(["nav", "nav-li-pricing", "nav-li-shop", "nav-list"]);
    });

    test("(5) no two nodes share an id on any fixture", () => {
        for (const name of ["base", "shifted", "rename", "insert-subtree", "insert-landmark"]) {
            const { report } = derive(name, c);
            expect(new Set(report.nodes.map((n) => n.id)).size).toBe(report.nodes.length);
        }
    });

    test("ancestor names stay out: renaming a region moves only the region's id", () => {
        const m = structuredClone(base.model);
        for (const n of m.nodes) {
            if (n.kind === "element" && n.attrs["data-fixture"] === "featured") {
                n.attrs["aria-label"] = "Highlights";
                n.name = "Highlights";
            }
        }
        expect(changed(base.ids, idsByKey(m, deriveNodeIds(m, ROUTE, c)))).toEqual(["featured"]);
    });

    test("viewport, bounds and computed style are not inputs; the route is", () => {
        const m = structuredClone(base.model);
        m.viewport = { width: 375, height: 812 };
        for (const n of m.nodes) {
            if (n.kind !== "element") continue;
            n.bounds = { x: 1, y: 2, width: 3, height: 4 };
            n.style = { display: "none" };
        }
        expect(idsByKey(m, deriveNodeIds(m, ROUTE, c))).toEqual(base.ids);
        const other = new Set(deriveNodeIds(base.model, "https://shop.example.test/other", c).nodes.map((n) => n.id));
        expect([...base.ids.values()].filter((id) => other.has(id))).toEqual([]);
    });

    test("a name that differs only in case, width or whitespace keeps its id", () => {
        const m = structuredClone(base.model);
        const link = m.nodes.find((n) => n.kind === "element" && n.attrs["data-fixture"] === "nav-shop")!;
        const text = "\n  ＳＨＯＰ​ ";
        // aria.rs names both from the collapsed text, as it does any content name.
        for (const n of m.nodes) {
            if (n.kind === "text" && n.parent === link.id) n.text = text;
            if (n.kind === "element" && ["nav-shop", "nav-li-shop"].includes(n.attrs["data-fixture"] ?? "")) n.name = text.trim().split(/\s+/).join(" ");
        }
        expect(link.kind === "element" && link.name).not.toBe("Shop");
        expect(idsByKey(m, deriveNodeIds(m, ROUTE, c))).toEqual(base.ids);
    });

    test("a control without a name is counted", () => {
        expect(base.report.unnamedControls).toBe(0);
        const m = structuredClone(base.model);
        for (const n of m.nodes) if (n.kind === "element" && n.attrs["data-fixture"] === "subscribe") n.name = null;
        expect(deriveNodeIds(m, ROUTE, c).unnamedControls).toBe(1);
    });

    test("role+name collisions use aria.rs's name: two Learn more links, two Add to cart buttons, two unnamed articles", () => {
        // The three nav listitems have different names (Shop, Pricing, About), though the name
        // input of their ids, the text they own, is empty for all three.
        expect(base.report.roleNameCollided).toBe(6);
    });

    test("nested content names: a rename moves exactly the nodes whose accessible name changed", () => {
        // A heading wrapping a link and a link wrapping a heading share one name, so both move.
        const names = derive("names", c);
        expect(names.ids.size).toBe(13);
        expect(changed(names.ids, derive("names-rename", c).ids)).toEqual(["card-link", "card-title", "story-link", "story-title"]);
    });

    test("an icon button inserted first hands no id to the differently named buttons after it", () => {
        const names = derive("names", c);
        const after = derive("names-insert", c);
        expect(names.report.collided).toBe(0);
        expect(changed(names.ids, after.ids)).toEqual([]);
        const old = new Set(names.ids.values());
        expect([...after.ids].filter(([k, id]) => !names.ids.has(k) && old.has(id))).toEqual([]);
    });

    test("a named node keeps its id when the text it owns changes", () => {
        // An article named by aria-label owns its role-less paragraph's text.
        const edit = (body: string) => {
            const m = withAttrs(base.model, { "card-apron": { "aria-label": "Apron card" } });
            for (const n of m.nodes) {
                if (n.kind === "element" && n.attrs["data-fixture"] === "card-apron") Object.assign(n, { name: "Apron card", name_source: "aria_label" });
                if (n.kind === "text" && n.text === "Washed linen, two pockets.") n.text = body;
            }
            return m;
        };
        const ids = (m: Model) => idsByKey(m, deriveNodeIds(m, ROUTE, c));
        expect(ids(edit("Washed linen, three pockets."))).toEqual(ids(edit("Washed linen, two pockets.")));
    });

    test("an unnamed control keeps its id when its text changes", () => {
        // A contenteditable textbox: textbox is not named from content, so its text is its value.
        const draft = (t: string) =>
            insertAfter(base.model, "email", (form) => [
                { ...element, id: 1000, parent: form, attrs: { "data-fixture": "note", role: "textbox", contenteditable: "" }, role: "textbox", role_source: "explicit" },
                { kind: "text", id: 1001, parent: 1000, text: t },
            ]);
        const before = deriveNodeIds(draft("Gift wrap"), ROUTE, c);
        expect(before.unnamedControls).toBe(1);
        const after = draft("Gift wrap, please");
        expect(idsByKey(after, deriveNodeIds(after, ROUTE, c))).toEqual(idsByKey(draft("Gift wrap"), before));
    });

    test("landmark ordinals count same-role landmarks in the landmark chain, not among DOM siblings", () => {
        // A second banner nav inside a role-less wrapper is still the banner's second nav.
        const m = insertAfter(base.model, "nav-about", () => [
            { ...element, id: 1000, parent: 2, attrs: { class: "wrap" } },
            { ...element, id: 1001, parent: 1000, tag: "nav", attrs: { "data-fixture": "util-nav" }, role: "navigation", role_source: "implicit" },
        ]);
        const report = deriveNodeIds(m, ROUTE, c);
        const chainOf = (node: number) => report.nodes.find((n) => n.node === node)!.chain;
        expect(chainOf(5)).toEqual([["banner", 0], ["navigation", 0]]);
        expect(chainOf(1001)).toEqual([["banner", 0], ["navigation", 1]]);
    });
});

describe("candidates differ only in how they separate same-role same-name nodes", () => {
    const collided = (c: NodeIdCandidate) => deriveNodeIds(load("base"), ROUTE, c).collided;
    test("A: two Learn more links, two Add to cart buttons, two unnamed articles, three nav listitems", () => {
        expect(collided("A")).toBe(9);
    });
    test("B: hrefs separate the links", () => {
        expect(collided("B")).toBe(7);
    });
    test("C: own text also separates the unnamed articles", () => {
        expect(collided("C")).toBe(5);
    });
    const moved = (before: Model, after: Model, c: NodeIdCandidate) =>
        changed(idsByKey(before, deriveNodeIds(before, ROUTE, c)), idsByKey(after, deriveNodeIds(after, ROUTE, c)));
    test("a same-name card inserted first moves the later cards' ordinals only where nothing else separates them", () => {
        const base = load("base");
        const m = insertAfter(base, "featured", mugCard());
        expect(moved(base, m, "A")).toEqual(["card-apron", "card-apron-add", "card-apron-more", "card-tray", "card-tray-add", "card-tray-more"]);
        expect(moved(base, m, "B")).toEqual(["card-apron", "card-apron-add", "card-tray", "card-tray-add"]);
        expect(moved(base, m, "C")).toEqual(["card-apron-add", "card-tray-add"]);
    });
    test("B: a form control's name and a DOM id that is not generated anchor same-name nodes", () => {
        const anchors = { "card-apron": { id: "apron" }, "card-tray": { id: "tray" }, "card-apron-add": { name: "add-apron" }, "card-tray-add": { name: "add-tray" } };
        const base = withAttrs(load("base"), anchors);
        expect(deriveNodeIds(base, ROUTE, "A").collided).toBe(9);
        expect(deriveNodeIds(base, ROUTE, "B").collided).toBe(3);
        const m = insertAfter(base, "featured", mugCard({ article: { id: "mug" }, button: { name: "add-mug" } }));
        expect(moved(base, m, "B")).toEqual([]);
        expect(moved(base, m, "A").length).toBe(6);
    });
    test("B: a generated DOM id and the name attribute of a non-control are not anchors", () => {
        const generated = withAttrs(load("base"), { "card-apron": { id: ":r1:" }, "card-tray": { id: ":r2:" } });
        expect(deriveNodeIds(generated, ROUTE, "B").collided).toBe(7);
        const named = (name: string) => withAttrs(load("base"), { newsletter: { name } });
        const ids = (m: Model) => idsByKey(m, deriveNodeIds(m, ROUTE, "B"));
        expect(ids(named("letters"))).toEqual(ids(named("news")));
    });
    test("the frozen candidate is A, the one that preserved the most ids on the local corpus", () => {
        expect(NODE_ID_CANDIDATE).toBe("A");
        expect(deriveNodeIds(load("base"), ROUTE)).toEqual(deriveNodeIds(load("base"), ROUTE, "A"));
    });
    test("a node's ordinal is its position among the nodes it collided with", () => {
        const r = deriveNodeIds(load("base"), ROUTE, "A");
        expect(r.nodes.filter((n) => n.role === "link" && n.ordinal === 1).length).toBe(1);
    });
});

describe("inputs", () => {
    test.each([
        ["  Add to\n cart ", "add to cart"],
        ["Ｓｈｏｐ", "shop"],
        ["Sh​op", "shop"],
        ["Ｓｈｏｐ­", "shop"],
    ])("normalizeName(%j) = %j", (input, out) => {
        expect(normalizeName(input)).toBe(out);
    });

    test.each([
        [":r1:", true],
        ["«r3»", true],
        ["radix-:r2:-content", true],
        ["radix-menu", true],
        ["headlessui-menu-button-7", true],
        ["section-2", true],
        ["el_1a2b3c4d", true],
        ["product-10234", true],
        ["email", false],
        ["main-content", false],
        ["pricing", false],
        ["faces", false],
    ])("isGeneratedDomId(%j) = %p", (id, generated) => {
        expect(isGeneratedDomId(id)).toBe(generated);
    });
});

describe("scripts/node-id-stability.ts tally", () => {
    const work = mkdtempSync(join(tmpdir(), "node-id-stability-"));
    afterAll(() => rmSync(work, { recursive: true, force: true }));
    /** A `mochi semantic --page-model` output dir: index.json plus one file per [model, viewport]. */
    function dir(name: string, pages: [unknown, string][]): string {
        const d = join(work, name);
        mkdirSync(join(d, "pages"), { recursive: true });
        const index = pages.map(([model, viewport], i) => {
            const [width, height] = viewport.split("x").map(Number);
            writeFileSync(join(d, "pages", `${i}.json`), JSON.stringify(model));
            return { url: ROUTE, viewport: { width, height }, file: `pages/${i}.json` };
        });
        writeFileSync(join(d, "index.json"), JSON.stringify({ pages: index }));
        return d;
    }
    // One id of 28 moves under every candidate: shared 27, |X| + |Y| = 56, union 29.
    const one = { pairs: 1, shared: 27, sizes: 56, union: 29, dice: 0.9643, jaccard: 0.931 };
    const all = <T>(t: T) => Object.fromEntries(NODE_ID_CANDIDATES.map((c) => [c, t]));

    test("pairs distinct captures per viewport, counts identical page models once, pairs viewports within a capture", () => {
        const first = dir("first", [[load("base"), "1440x900"], [load("rename"), "375x812"]]);
        const second = dir("second", [[load("rename"), "1440x900"]]);
        const clone = dir("clone", [[load("base"), "1440x900"], [{ schema: "mochi.page-model/1" }, "1440x900"]]);
        const r = stabilityReport([first, second, clone]);
        expect([r.page_models, r.distinct_page_models, r.identical_page_models_skipped, r.invalid.length]).toEqual([4, 3, 1, 1]);
        expect(r.recapture).toEqual(all(one));
        const route = (r.sites["shop.example.test"] as { routes: Record<string, Record<string, unknown>> }).routes[ROUTE]!;
        expect(route.between_viewports).toEqual(all(one));
        expect(route.mean_collided_on_candidate_inputs).toEqual({ A: 9, B: 7, C: 5 });
        expect([route.mean_role_name_collided, route.mean_unnamed_controls]).toEqual([6, 0]);
        expect(r.best_by_recapture).toEqual([...NODE_ID_CANDIDATES]);
    });

    const shared = (r: ReturnType<typeof stabilityReport>) => Object.fromEntries(NODE_ID_CANDIDATES.map((c) => [c, r.recapture[c]!.shared]));

    test("names the candidate that kept the most ids: an href change moves a link's id under B and C only", () => {
        const base = load("base");
        const r = stabilityReport([dir("href", [[base, "1440x900"], [withAttrs(base, { "card-apron-more": { href: "/p/apron?ref=home" } }), "1440x900"]])]);
        expect(shared(r)).toEqual({ A: 28, B: 27, C: 27 });
        expect(r.best_by_recapture).toEqual(["A"]);
    });

    test("the rate is over id sets, so it cannot see an id handed to another element", () => {
        // Under A the inserted card takes the apron's ids and the apron the tray's (the ordinal
        // test above), yet every old id is still present; only the 3 new ones are unmatched.
        const base = load("base");
        const r = stabilityReport([dir("mug", [[base, "1440x900"], [insertAfter(base, "featured", mugCard()), "1440x900"]])]);
        expect(shared(r)).toEqual({ A: 28, B: 28, C: 28 });
        expect(r.recapture.A!.sizes).toBe(59);
    });
});
