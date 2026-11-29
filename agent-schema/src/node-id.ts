// Stable node ids (D4): `n_` + the first 64 bits of a SHA-256 over what identifies a node on its
// route, so an agent's reference survives a recapture of an unchanged page. Capture indices are
// never an input. D27 uses these ids as the identity of the items in J_t, so a recapture that
// moves ids lowers J even when the page did not change; `scripts/node-id-stability.ts` measures
// how many ids survive a recapture, which indicates (but does not bound) J under recapture.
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
 * The frozen choice: the candidate that preserved the most ids, as the plan's rule asks. Measured
 * with scripts/node-id-stability.ts on every local capture of the three corpus sites, over every
 * pair of distinct captures of the same route and viewport, including recaptures made on a later
 * day: A kept the most ids, B fewer and C fewer still. Same-day re-runs alone tie A and B. B loses
 * an id when a link keeps its name but its href changes, or when a DOM id appears or changes; C
 * also loses one when an unnamed node's own text changes. B's and C's keys refine A's, so their
 * collision counts are never above A's; A's cost is that a same-name node inserted earlier moves
 * the later ones' ordinals (see the candidate tests), which the measured rate cannot see because
 * it compares id sets. Changing the choice changes every published id, so it would be a new id
 * version (`mochi.node-id/2`), not a silent revision.
 */
export const NODE_ID_CANDIDATE: NodeIdCandidate = "A";

/** ARIA 1.2 landmark roles. A landmark scopes the ordinals of everything inside it. */
const LANDMARKS: ReadonlySet<string> = new Set(["banner", "complementary", "contentinfo", "form", "main", "navigation", "region", "search"]);

/** Controls, as src/semantic/ir/aria.rs `INTERACTIVE` lists them (that list is the definition). */
const CONTROLS: ReadonlySet<string> = new Set([
    "button", "link", "tab", "checkbox", "radio", "switch", "textbox", "searchbox", "combobox", "listbox", "option",
    "slider", "spinbutton", "menuitem", "menuitemcheckbox", "menuitemradio", "treeitem", "gridcell",
]);

/**
 * Roles aria.rs names from content although ARIA 1.2 does not: its NAME_FROM_CONTENT minus the
 * roles of ARIA 1.2 section 5.2.8.5 (https://www.w3.org/TR/wai-aria-1.2/#namefromcontent); section
 * 5.2.8.4 lists `listitem` as name from author. Such a name repeats the text of the link inside the
 * listitem, so a rename of that link would move both ids. For these roles a content name is
 * replaced by the text the node owns. Every other role keeps aria.rs's name: a heading that wraps
 * a link, a link that wraps a heading and an icon button named by its image's alt all keep their
 * names, and a heading moves with the link it wraps when that link is renamed, because both
 * accessible names changed.
 */
const OWN_TEXT_NAMED: ReadonlySet<string> = new Set(["listitem"]);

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
    /**
     * Nodes that share role and normalized accessible name (aria.rs's name, not the id's name
     * input) with another node in the same landmark chain: the role+name collisions D27 reports.
     */
    roleNameCollided: number;
    /** Controls with no accessible name. */
    unnamedControls: number;
}

/**
 * NFKC, format characters removed, whitespace collapsed, lowercased. Unlike check.ts `fold`, which
 * turns punctuation into spaces for loose text matching, this keeps punctuation: "C++" and "C"
 * are different names.
 */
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

    // Text a node owns: its text nodes that are not inside a descendant with a role. It stands in for
    // a content name ARIA does not give (OWN_TEXT_NAMED) and is C's extra input.
    const ownText: string[] = nodes.map(() => "");
    nodes.forEach((n, i) => {
        if (n.kind !== "text") return;
        const o = owner[i];
        if (o !== undefined) ownText[o] += ` ${n.text}`;
    });

    const groups = new Map<string, number>();
    const roleNames = new Map<string, number>();
    const pending: { i: number; role: string; chain: readonly LandmarkStep[]; key: string; inputs: unknown[]; roleName: string }[] = [];
    let unnamedControls = 0;
    nodes.forEach((n, i) => {
        const role = roleAt[i];
        if (n.kind !== "element" || role === null || role === undefined) return;
        const accessibleName = normalizeName(n.name ?? "");
        const name = n.name_source === "content" && OWN_TEXT_NAMED.has(role) ? normalizeName(ownText[i]!) : accessibleName;
        if (CONTROLS.has(role) && accessibleName === "") unnamedControls++;
        const chain = LANDMARKS.has(role) ? ownChain[i]! : chains[i]!;
        const roleName = canonicalize([chain, role, accessibleName]);
        roleNames.set(roleName, (roleNames.get(roleName) ?? 0) + 1);
        const inputs: unknown[] = [chain, role, name];
        if (candidate !== "A") inputs.push(anchorOf(role, n.tag, n.attrs));
        if (candidate === "C") inputs.push(name === "" && !CONTROLS.has(role) && !LANDMARKS.has(role) ? normalizeName(ownText[i]!) : null);
        const key = canonicalize(inputs);
        groups.set(key, (groups.get(key) ?? 0) + 1);
        pending.push({ i, role, chain, key, inputs, roleName });
    });

    const next = new Map<string, number>();
    const seen = new Set<string>();
    let collided = 0;
    let roleNameCollided = 0;
    const out: DerivedNode[] = pending.map(({ i, role, chain, key, inputs, roleName }) => {
        const ordinal = next.get(key) ?? 0;
        next.set(key, ordinal + 1);
        if (groups.get(key)! > 1) collided++;
        if (roleNames.get(roleName)! > 1) roleNameCollided++;
        const id = `n_${sha256Hex(canonicalize(["mochi.node-id/1", routeKey, ...inputs, ordinal])).slice(0, 16)}`;
        if (seen.has(id)) throw new Error(`node id ${id} repeats on ${routeKey}`);
        seen.add(id);
        return { node: nodes[i]!.id, id, role, chain, ordinal };
    });
    return { candidate, nodes: out, collided, roleNameCollided, unnamedControls };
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
