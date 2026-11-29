// Node-id invariants on the committed fixture pairs (benchmarks/fixtures/agent/pages/stability).
// The fixtures are a synthetic shop page and four variants of it, written as capture evidence and
// run through `mochi semantic --page-model` (feat/page-model 6775eae), so roles and names are what
// aria.rs computes. `shifted` adds indentation text nodes and a role-less wrapper, and its
// attribute keys were then reversed (Rust writes them sorted); `rename` renames one nav link;
// `insert-subtree` adds a section to main; `insert-landmark` adds a nav before the header's nav.
// Every element there carries `data-fixture=<key>`, which no candidate reads, so a node can be
// paired across variants and "which ids changed" is a set of keys.
import { describe, expect, test } from "bun:test";
import { join } from "node:path";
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
        for (const n of m.nodes) if (n.kind === "text" && n.parent === link.id) n.text = "\n  ＳＨＯＰ​ ";
        expect(idsByKey(m, deriveNodeIds(m, ROUTE, c))).toEqual(base.ids);
    });

    test("a control without a name is counted", () => {
        expect(base.report.unnamedControls).toBe(0);
        const m = structuredClone(base.model);
        for (const n of m.nodes) if (n.kind === "element" && n.attrs["data-fixture"] === "subscribe") n.name = null;
        expect(deriveNodeIds(m, ROUTE, c).unnamedControls).toBe(1);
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
    test("a same-name card inserted first moves the later cards' ordinals only where nothing else separates them", () => {
        const base = load("base");
        const m = structuredClone(base);
        const region = m.nodes.findIndex((n) => n.kind === "element" && n.attrs["data-fixture"] === "featured");
        const regionId = m.nodes[region]!.id;
        const el = { kind: "element", tag: "article", attrs: { "data-fixture": "card-mug" }, style: {}, bounds: null, role: "article", role_source: "implicit", name: null, name_source: null } as const;
        m.nodes.splice(
            region + 1,
            0,
            { ...el, id: 1000, parent: regionId },
            { ...el, id: 1001, parent: 1000, tag: "a", attrs: { "data-fixture": "card-mug-more", href: "/p/mug" }, role: "link", name: "Learn more", name_source: "content" },
            { kind: "text", id: 1002, parent: 1001, text: "Learn more" },
        );
        const moved = (c: NodeIdCandidate) => changed(idsByKey(base, deriveNodeIds(base, ROUTE, c)), idsByKey(m, deriveNodeIds(m, ROUTE, c)));
        expect(moved("A")).toEqual(["card-apron", "card-apron-more", "card-tray", "card-tray-more"]);
        expect(moved("B")).toEqual(["card-apron", "card-tray"]);
        expect(moved("C")).toEqual([]);
    });
    test("the frozen candidate is B", () => {
        expect(NODE_ID_CANDIDATE).toBe("B");
        expect(deriveNodeIds(load("base"), ROUTE)).toEqual(deriveNodeIds(load("base"), ROUTE, "B"));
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
