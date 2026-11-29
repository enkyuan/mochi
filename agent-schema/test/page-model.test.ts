import { describe, expect, test } from "bun:test";
import { join } from "node:path";
import { PageModel, checkPageModel, validatePageModel } from "../src/page-model";
import type { PageModel as Model } from "../src/page-model";
import { listJson, readJson, root } from "./helpers";

const stabilityDir = join(root, "..", "benchmarks", "fixtures", "agent", "pages", "stability");
const loadModel = (name: string): Model => PageModel.parse(readJson(join(stabilityDir, `${name}.page-model.json`)));

const base = () => structuredClone(loadModel("base"));

describe("page model schema", () => {
    test("every stability fixture (mochi semantic --page-model output) validates", () => {
        const files = listJson(stabilityDir);
        expect(files.length).toBe(8);
        for (const file of files) expect(validatePageModel(readJson(join(stabilityDir, file)))).toMatchObject({ ok: true });
    });

    test("absent values are null, as the Rust emitter writes them", () => {
        const m = base();
        const html = m.nodes[0]!;
        expect(html).toMatchObject({ kind: "element", parent: null, role: null, name: null, role_source: null, name_source: null });
    });

    test("an unknown field is a schema error (strict objects catch field drift)", () => {
        const m = base() as unknown as { nodes: Record<string, unknown>[] };
        m.nodes[0]!.hidden = true;
        expect(validatePageModel(m)).toMatchObject({ ok: false, phase: "schema" });
    });

    test("another page-model version is refused", () => {
        expect(validatePageModel({ ...base(), schema: "mochi.page-model/2" })).toMatchObject({ ok: false, phase: "schema" });
    });

    test("a missing field is refused rather than defaulted", () => {
        const m = base() as unknown as { nodes: Record<string, unknown>[] };
        delete m.nodes[2]!.name_source;
        expect(validatePageModel(m)).toMatchObject({ ok: false, phase: "schema" });
    });

    test("a parent that is not an earlier node is a check error", () => {
        const m = base();
        m.nodes[1]!.parent = 5;
        expect(checkPageModel(m)).toEqual([{ path: ["nodes", 1, "parent"], code: "dangling_reference", message: "parent 5 is not an earlier node" }]);
        m.nodes[1]!.parent = 9999;
        expect(validatePageModel(m)).toMatchObject({ ok: false, phase: "check" });
    });

    test("a repeated node id is a check error", () => {
        const m = base();
        m.nodes[3]!.id = 2;
        expect(checkPageModel(m).map((i) => i.code)).toContain("duplicate_id");
    });
});
