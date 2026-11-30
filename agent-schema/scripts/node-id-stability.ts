// How well each node-id candidate survives a recapture (local report; the corpus is not in git).
//
//   bun agent-schema/scripts/node-id-stability.ts [--out report.json] <page-model dir>...
//
// Each dir is the output of `mochi semantic <capture> --page-model -o <dir>` (index.json and
// pages/). Page models are grouped by URL and viewport, and a byte-identical page model counts
// once, whether it comes from a copied capture dir or from a distinct capture (different evidence
// bytes) that produced the same model. That weights each distinct page model once rather than each
// capture: a weighting choice, not clone removal; counting one model per capture dir gives more
// identical pairs and so higher rates. Pairs are every two distinct page models of the same URL
// and viewport (recapture) and every two viewports inside one capture (between viewports). Per pair X,
// Y of id sets it sums |X ∩ Y|, |X| + |Y| and |X ∪ Y| and reports the pooled Dice coefficient
// (2 Σ|X ∩ Y| / Σ(|X| + |Y|)) and the pooled Jaccard index (Σ|X ∩ Y| / Σ|X ∪ Y|).
//
// The item set is every node with an id, hidden and aria-hidden nodes included. D27's J is over
// visible typed items (D20) and T0 text items have no id yet, so these rates are indicative of J
// under recapture, not a bound on it. Id sets are compared, so an id that an ordinal shift hands
// to a different element counts as kept: the rate cannot see the handover that B's and C's extra
// inputs make rarer, so it can only favour A.
//
// Per route it also reports, per candidate, the nodes told apart only by ordinal (`collided`, on
// the candidate's own inputs), the role+name collisions (aria.rs name in landmark scope, the
// same for every candidate) and the unnamed controls. The JSON report goes to --out or stdout.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { NODE_ID_CANDIDATES, deriveNodeIds } from "../src/node-id";
import type { NodeIdCandidate, NodeIdReport } from "../src/node-id";
import { validatePageModel } from "../src/page-model";

type Entry = { url: string; viewport: { width: number; height: number } | null; file: string };
type Model = { dir: string; url: string; viewport: string; sha: string; reports: Record<NodeIdCandidate, NodeIdReport | Error> };
type Tally = { pairs: number; shared: number; sizes: number; union: number };
type Tallies = Record<NodeIdCandidate, Tally>;

const tally = (): Tallies =>
    Object.fromEntries(NODE_ID_CANDIDATES.map((c) => [c, { pairs: 0, shared: 0, sizes: 0, union: 0 }])) as Tallies;
const idsOf = (m: Model, c: NodeIdCandidate): Set<string> | undefined => {
    const r = m.reports[c];
    return r instanceof Error ? undefined : new Set(r.nodes.map((n) => n.id));
};
function addPair(t: Tallies, a: Model, b: Model) {
    for (const c of NODE_ID_CANDIDATES) {
        const x = idsOf(a, c);
        const y = idsOf(b, c);
        if (!x || !y) continue;
        let both = 0;
        for (const id of x) if (y.has(id)) both++;
        t[c].pairs++;
        t[c].shared += both;
        t[c].sizes += x.size + y.size;
        t[c].union += x.size + y.size - both;
    }
}
const round = (x: number) => Number(x.toFixed(4));
const rate = (t: Tallies) =>
    Object.fromEntries(
        NODE_ID_CANDIDATES.map((c) => {
            const { pairs, shared, sizes, union } = t[c];
            return [c, { pairs, shared, sizes, union, dice: sizes ? round((2 * shared) / sizes) : null, jaccard: union ? round(shared / union) : null }];
        }),
    );
/**
 * Every candidate with the highest pooled Dice, compared exactly on the integer counts; more than
 * one is a tie. Jaccard ranks them the same while every candidate identifies the same nodes.
 */
function best(t: Tallies): NodeIdCandidate[] {
    const atLeast = (a: NodeIdCandidate, b: NodeIdCandidate) => t[a].shared * t[b].sizes >= t[b].shared * t[a].sizes;
    return NODE_ID_CANDIDATES.filter((c) => NODE_ID_CANDIDATES.every((d) => atLeast(c, d)));
}

const groupBy = <T>(items: T[], key: (t: T) => string): Map<string, T[]> => {
    const m = new Map<string, T[]>();
    for (const it of items) m.set(key(it), [...(m.get(key(it)) ?? []), it]);
    return m;
};

export function stabilityReport(dirs: readonly string[]) {
    const invalid: { file: string; phase: string; issues: number }[] = [];
    const models: Model[] = [];
    const seen = new Set<string>();
    let identicalSkipped = 0;
    for (const dir of dirs) {
        const index = JSON.parse(readFileSync(join(dir, "index.json"), "utf8")) as { pages: Entry[] };
        for (const entry of index.pages) {
            const path = join(dir, entry.file);
            const bytes = readFileSync(path);
            const viewport = entry.viewport ? `${entry.viewport.width}x${entry.viewport.height}` : "none";
            const sha = createHash("sha256").update(bytes).digest("hex");
            const result = validatePageModel(JSON.parse(bytes.toString("utf8")));
            if (!result.ok) {
                invalid.push({ file: path, phase: result.phase, issues: result.issues.length });
                continue;
            }
            const key = `${entry.url}\n${viewport}\n${sha}`;
            if (seen.has(key)) identicalSkipped++;
            seen.add(key);
            const reports = {} as Model["reports"];
            for (const c of NODE_ID_CANDIDATES) {
                try {
                    reports[c] = deriveNodeIds(result.value, entry.url, c);
                } catch (e) {
                    reports[c] = e instanceof Error ? e : new Error(String(e));
                }
            }
            models.push({ dir, url: entry.url, viewport, sha, reports });
        }
    }

    // Each distinct page model once per URL and viewport (see the header: a weighting choice).
    const distinct = [...groupBy(models, (m) => `${m.url}\n${m.viewport}\n${m.sha}`).values()].map((g) => g[0]!);
    const sites: Record<string, unknown> = {};
    const overall = tally();
    for (const [site, siteModels] of groupBy(distinct, (m) => new URL(m.url).host)) {
        const siteRecapture = tally();
        const siteViewports = tally();
        const routes: Record<string, unknown> = {};
        for (const [url, routeModels] of groupBy(siteModels, (m) => m.url)) {
            const recapture = tally();
            for (const group of groupBy(routeModels, (m) => m.viewport).values()) {
                for (let i = 0; i < group.length; i++) for (let j = i + 1; j < group.length; j++) {
                    for (const t of [recapture, siteRecapture, overall]) addPair(t, group[i]!, group[j]!);
                }
            }
            // Viewport pairs come from one capture each; a pair of files seen in another capture counts once.
            const viewports = tally();
            const pairsSeen = new Set<string>();
            for (const group of groupBy(models.filter((m) => m.url === url), (m) => m.dir).values()) {
                for (let i = 0; i < group.length; i++) for (let j = i + 1; j < group.length; j++) {
                    const [a, b] = [group[i]!, group[j]!];
                    const pair = [a.sha, b.sha].sort().join("");
                    if (a.viewport === b.viewport || pairsSeen.has(pair)) continue;
                    pairsSeen.add(pair);
                    for (const t of [viewports, siteViewports]) addPair(t, a, b);
                }
            }
            const mean = (f: (r: NodeIdReport) => number, c: NodeIdCandidate) => {
                const rs = routeModels.map((m) => m.reports[c]).filter((r): r is NodeIdReport => !(r instanceof Error));
                return rs.length ? Number((rs.reduce((s, r) => s + f(r), 0) / rs.length).toFixed(1)) : null;
            };
            routes[url] = {
                captures: routeModels.length,
                viewports: [...new Set(routeModels.map((m) => m.viewport))].sort(),
                recapture: rate(recapture),
                between_viewports: rate(viewports),
                mean_identified: mean((r) => r.nodes.length, "A"),
                mean_collided_on_candidate_inputs: Object.fromEntries(NODE_ID_CANDIDATES.map((c) => [c, mean((r) => r.collided, c)])),
                mean_role_name_collided: mean((r) => r.roleNameCollided, "A"),
                mean_unnamed_controls: mean((r) => r.unnamedControls, "A"),
                duplicate_id_errors: Object.fromEntries(NODE_ID_CANDIDATES.map((c) => [c, routeModels.filter((m) => m.reports[c] instanceof Error).length])),
            };
        }
        sites[site] = { recapture: rate(siteRecapture), between_viewports: rate(siteViewports), routes };
    }

    return {
        kind: "node-id-stability",
        reading:
            "pooled Dice and Jaccard over every node with an id, hidden ones included; indicative of J under recapture (D27), not a bound on it. Id sets are compared, so an id handed to a different element (an ordinal shift) counts as kept. Pairs are over distinct page models: identical page models of one URL and viewport count once, even when they come from distinct captures, which weights each distinct model once rather than each capture",
        page_models: models.length,
        distinct_page_models: distinct.length,
        identical_page_models_skipped: identicalSkipped,
        invalid,
        recapture: rate(overall),
        best_by_recapture: best(overall),
        sites,
    };
}

if (import.meta.main) {
    const args = process.argv.slice(2);
    let out: string | undefined;
    const dirs: string[] = [];
    for (let i = 0; i < args.length; i++) {
        if (args[i] === "--out") out = args[++i];
        else dirs.push(args[i]!);
    }
    if (dirs.length === 0 || (args.includes("--out") && !out)) {
        console.error("usage: node-id-stability.ts [--out report.json] <page-model dir>...");
        process.exit(2);
    }
    const text = `${JSON.stringify(stabilityReport(dirs), null, 2)}\n`;
    if (out) writeFileSync(out, text);
    else process.stdout.write(text);
}
