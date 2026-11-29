// Stable node ids (D4): `n_` + the first 64 bits of a SHA-256 over what identifies a node on its
// route, so an agent's reference survives a recapture of an unchanged page. Capture indices are
// never an input. D27 uses these ids as the identity of the items in J_t, so a recapture that
// moves ids lowers J even when the page did not change; `scripts/node-id-stability.ts` measures
// that rate, which bounds J under recapture from above.
//
// Every candidate hashes the route key, the landmark chain, the role, the normalized name and an
// ordinal; the candidates differ in what else tells same-role same-name nodes apart:
//   A  nothing else;
//   B  a stable anchor when there is one: a link's href, a form control's `name`, a DOM id that
//      does not look generated;
//   C  as B, plus the node's own text when it is unnamed and neither a control nor a landmark
//      (a landmark's chain already sets it apart, and its own text is every paragraph in it).
// The landmark chain is the landmark ancestors as (role, ordinal among same-role landmarks in the
// same parent chain). Ancestor names are never an input, so renaming a region does not move
// anything inside it. Nodes whose inputs are equal get ordinals in document order; that is the
// collision rule, and `collided` counts the nodes it applied to.
import { canonicalize, sha256Hex } from "./hash";
import type { NodeId } from "./primitives";
import type { PageModel } from "./page-model";

export const NODE_ID_CANDIDATES = ["A", "B", "C"] as const;
export type NodeIdCandidate = (typeof NODE_ID_CANDIDATES)[number];

/**
 * The frozen choice, made with scripts/node-id-stability.ts on the local corpus (three sites,
 * every pair of distinct captures of the same route and viewport): A and B preserved exactly the
 * same ids and C fewer, because own text changes between captures. B leaves no more nodes than A
 * to the ordinal rule on any route and fewer on one site, and the ordinal is what moves when a
 * same-name node is inserted earlier (see the candidate tests). Changing it changes every
 * published id, so it would be a new id version (`mochi.node-id/2`), not a silent revision.
 */
export const NODE_ID_CANDIDATE: NodeIdCandidate = "B";

/** ARIA 1.2 landmark roles. A landmark scopes the ordinals of everything inside it. */
const LANDMARKS: ReadonlySet<string> = new Set(["banner", "complementary", "contentinfo", "form", "main", "navigation", "region", "search"]);

/** Controls, as src/semantic/ir/aria.rs `INTERACTIVE` lists them (that list is the definition). */
const CONTROLS: ReadonlySet<string> = new Set([
    "button", "link", "tab", "checkbox", "radio", "switch", "textbox", "searchbox", "combobox", "listbox", "option",
    "slider", "spinbutton", "menuitem", "menuitemcheckbox", "menuitemradio", "treeitem", "gridcell",
]);

/** Roles that take a node out of the accessibility tree. aria.rs drops them when explicit, but an `img` with empty alt keeps `presentation`. */
const NO_NODE: ReadonlySet<string> = new Set(["none", "presentation"]);

/** One step of a landmark chain. */
export type LandmarkStep = readonly [role: string, ordinal: number];

export interface DerivedNode {
    /** The page-model node (its capture index). */
    node: number;
    id: NodeId;
    role: string;
    /** Landmark ancestors, outermost first; a landmark's own chain ends with itself. */
    chain: readonly LandmarkStep[];
    /** Position among nodes whose other inputs are equal; 0 unless they collided. */
    ordinal: number;
}

export interface NodeIdReport {
    candidate: NodeIdCandidate;
    nodes: DerivedNode[];
    /** Nodes that shared every other input with another node, so only the ordinal tells them apart. */
    collided: number;
    /** Controls with no accessible name. */
    unnamedControls: number;
}

/** NFKC, format characters removed, whitespace collapsed, lowercased. */
export const normalizeName = (s: string): string =>
    s.normalize("NFKC").replace(/\p{Cf}/gu, "").replace(/\s+/gu, " ").trim().toLowerCase();

/**
 * A DOM id that looks machine-made and may differ between builds or renders: React `useId`
 * (`:r1:`, `«r1»`), library prefixes, long digit runs, hex runs and numeric suffixes.
 */
export function isGeneratedDomId(id: string): boolean {
    return (
        /[:«»]/.test(id) ||
        /[0-9]{3,}/.test(id) ||
        /(?=[0-9a-f]*[0-9])[0-9a-f]{6,}/i.test(id) ||
        /(^|[-_])[0-9]+$/.test(id) ||
        /^(radix|headlessui|mui|react-aria|reach|downshift|ember|yui|ext-gen|j_id)([-_:]|$)/i.test(id)
    );
}

const FORM_CONTROL_TAGS: ReadonlySet<string> = new Set(["input", "select", "textarea", "button"]);

function anchorOf(role: string, tag: string, attrs: Readonly<Record<string, string>>): string | null {
    const href = attrs.href?.trim();
    if (role === "link" && href) return `href:${href}`;
    const name = attrs.name?.trim();
    if (FORM_CONTROL_TAGS.has(tag) && name) return `name:${name}`;
    const id = attrs.id?.trim();
    if (id && !isGeneratedDomId(id)) return `id:${id}`;
    return null;
}

const chainKey = (chain: readonly LandmarkStep[]): string => chain.map(([r, k]) => `${r}#${k}`).join("/");

/**
 * Ids for every node with a role (other than none/presentation), in document order.
 * Throws if two nodes would get the same id, which the ordinal rule leaves to a 64-bit hash collision.
 */
export function deriveNodeIds(model: PageModel, routeKey: string, candidate: NodeIdCandidate = NODE_ID_CANDIDATE): NodeIdReport {
    const { nodes } = model;
    const at = new Map<number, number>();
    nodes.forEach((n, i) => at.set(n.id, i));
    const parentAt = (i: number): number | undefined => {
        const p = nodes[i]!.parent;
        return p === null ? undefined : at.get(p);
    };

    // Per position: the role if the node gets an id, the nearest such ancestor, and the landmark chain.
    const roleAt: (string | null)[] = [];
    const owner: (number | undefined)[] = [];
    const chains: (readonly LandmarkStep[])[] = [];
    const ownChain: (readonly LandmarkStep[])[] = [];
    const landmarkCount = new Map<string, number>();
    nodes.forEach((n, i) => {
        const p = parentAt(i);
        roleAt.push(n.kind === "element" && n.role !== null && !NO_NODE.has(n.role) ? n.role : null);
        owner.push(p === undefined ? undefined : roleAt[p] !== null ? p : owner[p]);
        const chain = p === undefined ? [] : ownChain[p]!;
        chains.push(chain);
        const role = roleAt[i];
        if (role !== null && role !== undefined && LANDMARKS.has(role)) {
            const scope = `${chainKey(chain)}|${role}`;
            const k = landmarkCount.get(scope) ?? 0;
            landmarkCount.set(scope, k + 1);
            ownChain.push([...chain, [role, k]]);
        } else ownChain.push(chain);
    });

    // Text a node owns: its text nodes that are not inside a descendant with a role. A content name
    // is replaced by this, so a descendant's rename cannot move its ancestor's id.
    const ownText: string[] = nodes.map(() => "");
    nodes.forEach((n, i) => {
        if (n.kind !== "text") return;
        const o = owner[i];
        if (o !== undefined) ownText[o] += ` ${n.text}`;
    });

    const groups = new Map<string, number>();
    const pending: { i: number; role: string; chain: readonly LandmarkStep[]; key: string; inputs: unknown[] }[] = [];
    let unnamedControls = 0;
    nodes.forEach((n, i) => {
        const role = roleAt[i];
        if (n.kind !== "element" || role === null || role === undefined) return;
        const name = normalizeName(n.name_source === "content" ? ownText[i]! : (n.name ?? ""));
        if (CONTROLS.has(role) && normalizeName(n.name ?? "") === "") unnamedControls++;
        const chain = LANDMARKS.has(role) ? ownChain[i]! : chains[i]!;
        const inputs: unknown[] = [chain, role, name];
        if (candidate !== "A") inputs.push(anchorOf(role, n.tag, n.attrs));
        if (candidate === "C") inputs.push(name === "" && !CONTROLS.has(role) && !LANDMARKS.has(role) ? normalizeName(ownText[i]!) : null);
        const key = canonicalize(inputs);
        groups.set(key, (groups.get(key) ?? 0) + 1);
        pending.push({ i, role, chain, key, inputs });
    });

    const next = new Map<string, number>();
    const seen = new Set<string>();
    let collided = 0;
    const out: DerivedNode[] = pending.map(({ i, role, chain, key, inputs }) => {
        const ordinal = next.get(key) ?? 0;
        next.set(key, ordinal + 1);
        if (groups.get(key)! > 1) collided++;
        const id = `n_${sha256Hex(canonicalize(["mochi.node-id/1", routeKey, ...inputs, ordinal])).slice(0, 16)}`;
        if (seen.has(id)) throw new Error(`node id ${id} repeats on ${routeKey}`);
        seen.add(id);
        return { node: nodes[i]!.id, id, role, chain, ordinal };
    });
    return { candidate, nodes: out, collided, unnamedControls };
}

/**
 * The ids that change when a landmark of `role` is inserted at `ordinal` among the same-role
 * landmarks directly inside `parent` (a chain from a report): every node in a same-role landmark
 * at or after that position, the landmark included, because its chain ordinal moves up by one.
 */
export function landmarkInsertMoves(report: NodeIdReport, parent: readonly LandmarkStep[], role: string, ordinal: number): Set<NodeId> {
    const prefix = chainKey(parent);
    return new Set(
        report.nodes
            .filter(({ chain }) => {
                if (chain.length <= parent.length || chainKey(chain.slice(0, parent.length)) !== prefix) return false;
                const [r, k] = chain[parent.length]!;
                return r === role && k >= ordinal;
            })
            .map((n) => n.id),
    );
}
