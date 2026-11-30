// The page model: what `mochi semantic <capture> --page-model` writes for one captured page
// (`mochi.page-model/1`, src/semantic/ir/build.rs `Doc::page_model` on feat/page-model). It is
// the input the agent-surface emitter reads, not part of the surface wire format, so it is not
// in the JSON Schema registry and it follows the Rust shape: absent values are `null`, bounds
// are floats, and attribute and text values are raw page strings. Node `id`s are capture
// indices; stable ids come from `deriveNodeIds` (node-id.ts).
import { z } from "zod";
import type { CheckIssue } from "./check";
import { fromZodIssues } from "./check";

export const PAGE_MODEL_SCHEMA = "mochi.page-model/1";

const Index = z.int().min(0);

/** A text node: one DOM text node, whitespace included. */
export const PageTextNode = z.strictObject({
    kind: z.literal("text"),
    id: Index,
    parent: Index.nullable(),
    text: z.string(),
});

/** An element with the facts the capture computed. Role and name come from aria.rs and are judged nowhere else. */
export const PageElementNode = z.strictObject({
    kind: z.literal("element"),
    id: Index,
    parent: Index.nullable(),
    tag: z.string(),
    attrs: z.record(z.string(), z.string()),
    style: z.record(z.string(), z.string()),
    bounds: z.strictObject({ x: z.number(), y: z.number(), width: z.number(), height: z.number() }).nullable(),
    /** An explicit role is the first token of the `role` attribute, lowercased, so it is not limited to `AriaRole`. */
    role: z.string().nullable(),
    role_source: z.enum(["explicit", "implicit"]).nullable(),
    name: z.string().nullable(),
    name_source: z.enum(["labelledby", "aria_label", "native_label", "content", "title", "placeholder"]).nullable(),
});

export const PageNode = z.discriminatedUnion("kind", [PageTextNode, PageElementNode]);

export const PageModel = z.strictObject({
    schema: z.literal(PAGE_MODEL_SCHEMA),
    url: z.string(),
    title: z.string(),
    viewport: z.strictObject({ width: Index, height: Index }).nullable(),
    nodes: z.array(PageNode),
});
export type PageTextNode = z.infer<typeof PageTextNode>;
export type PageElementNode = z.infer<typeof PageElementNode>;
export type PageNode = z.infer<typeof PageNode>;
export type PageModel = z.infer<typeof PageModel>;

/**
 * What the schema cannot say and `deriveNodeIds` relies on: ids are unique, and every parent is
 * a node that comes earlier in `nodes` (document order, as the capture writes it).
 */
export function checkPageModel(model: PageModel): CheckIssue[] {
    const out: CheckIssue[] = [];
    const seen = new Set<number>();
    model.nodes.forEach((node, i) => {
        if (node.parent !== null && !seen.has(node.parent)) {
            out.push({ path: ["nodes", i, "parent"], code: "dangling_reference", message: `parent ${node.parent} is not an earlier node` });
        }
        if (seen.has(node.id)) out.push({ path: ["nodes", i, "id"], code: "duplicate_id", message: `node id ${node.id} repeats` });
        seen.add(node.id);
    });
    return out;
}

export type PageModelResult = { ok: true; value: PageModel } | { ok: false; phase: "schema" | "check"; issues: CheckIssue[] };

/** Parse, then check, like `validateSurface`. */
export function validatePageModel(input: unknown): PageModelResult {
    const parsed = PageModel.safeParse(input);
    if (!parsed.success) return { ok: false, phase: "schema", issues: fromZodIssues(parsed.error) };
    const found = checkPageModel(parsed.data);
    return found.length === 0 ? { ok: true, value: parsed.data } : { ok: false, phase: "check", issues: found };
}
