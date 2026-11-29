// How well each node-id candidate survives a recapture (local report; the corpus is not in git).
//
//   bun agent-schema/scripts/node-id-stability.ts [--out report.json] <page-model dir>...
//
// Each dir is the output of `mochi semantic <capture> --page-model -o <dir>` (index.json and
// pages/). Page models are grouped by URL and viewport; identical files count once, so cloned
// captures do not inflate the rate. For every pair of distinct captures of the same URL and
// viewport, and for every pair of viewports inside one capture, `preserved` is the share of one
// side's ids found on the other, pooled over both directions and all pairs. An id that survives
// can still name a different element, so this bounds J under recapture from above (D27); it is
// not an identity check. Per route it also reports, per candidate, the nodes that collided
// (told apart only by ordinal) and the unnamed controls. The JSON report goes to --out or stdout.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { NODE_ID_CANDIDATES, deriveNodeIds } from "../src/node-id";
import type { NodeIdCandidate, NodeIdReport } from "../src/node-id";
import { validatePageModel } from "../src/page-model";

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

type Entry = { url: string; viewport: { width: number; height: number } | null; file: string };
type Model = { dir: string; url: string; viewport: string; sha: string; reports: Record<NodeIdCandidate, NodeIdReport | Error>; nodes: number };

const invalid: { file: string; phase: string; issues: number }[] = [];
const models: Model[] = [];
const seen = new Set<string>();
let duplicateFiles = 0;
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
        const clone = seen.has(key);
        seen.add(key);
        const reports = {} as Model["reports"];
        for (const c of NODE_ID_CANDIDATES) {
            try {
                reports[c] = deriveNodeIds(result.value, entry.url, c);
            } catch (e) {
                reports[c] = e instanceof Error ? e : new Error(String(e));
            }
        }
        if (clone) duplicateFiles++;
        models.push({ dir, url: entry.url, viewport, sha, reports, nodes: result.value.nodes.length });
    }
}

type Tally = { pairs: number; kept: number; total: number };
const tally = (): Record<NodeIdCandidate, Tally> =>
    Object.fromEntries(NODE_ID_CANDIDATES.map((c) => [c, { pairs: 0, kept: 0, total: 0 }])) as Record<NodeIdCandidate, Tally>;
const idsOf = (m: Model, c: NodeIdCandidate): Set<string> | undefined => {
    const r = m.reports[c];
    return r instanceof Error ? undefined : new Set(r.nodes.map((n) => n.id));
};
function addPair(t: Record<NodeIdCandidate, Tally>, a: Model, b: Model) {
    for (const c of NODE_ID_CANDIDATES) {
        const x = idsOf(a, c);
        const y = idsOf(b, c);
        if (!x || !y) continue;
        let both = 0;
        for (const id of x) if (y.has(id)) both++;
        t[c].pairs++;
        t[c].kept += 2 * both;
        t[c].total += x.size + y.size;
    }
}
const rate = (t: Record<NodeIdCandidate, Tally>) =>
    Object.fromEntries(NODE_ID_CANDIDATES.map((c) => [c, { pairs: t[c].pairs, kept: t[c].kept, total: t[c].total, preserved: t[c].total ? Number((t[c].kept / t[c].total).toFixed(4)) : null }]));

const host = (url: string) => new URL(url).host;
const groupBy = <T>(items: T[], key: (t: T) => string): Map<string, T[]> => {
    const m = new Map<string, T[]>();
    for (const it of items) m.set(key(it), [...(m.get(key(it)) ?? []), it]);
    return m;
};
// Distinct files only: a byte-identical clone of a capture is not a recapture.
const distinct = [...groupBy(models, (m) => `${m.url}\n${m.viewport}\n${m.sha}`).values()].map((g) => g[0]!);

const sites: Record<string, unknown> = {};
const overall = tally();
for (const [site, siteModels] of groupBy(distinct, (m) => host(m.url))) {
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
            mean_collided: Object.fromEntries(NODE_ID_CANDIDATES.map((c) => [c, mean((r) => r.collided, c)])),
            mean_unnamed_controls: mean((r) => r.unnamedControls, "A"),
            duplicate_id_errors: Object.fromEntries(NODE_ID_CANDIDATES.map((c) => [c, routeModels.filter((m) => m.reports[c] instanceof Error).length])),
        };
    }
    sites[site] = { recapture: rate(siteRecapture), between_viewports: rate(siteViewports), routes };
}

// Rates compared exactly on the integer counts (cross-multiplied), so a tie is reported as one.
const atLeast = (a: NodeIdCandidate, b: NodeIdCandidate) => overall[a].kept * overall[b].total >= overall[b].kept * overall[a].total;
const best = NODE_ID_CANDIDATES.filter((c) => NODE_ID_CANDIDATES.every((d) => atLeast(c, d)));
const report = {
    kind: "node-id-stability",
    reading: "preserved is an upper bound on J under recapture (D27): a kept id can still name a different element",
    page_models: models.length,
    distinct_page_models: distinct.length,
    cloned_files_skipped: duplicateFiles,
    invalid,
    recapture: rate(overall),
    /** Every candidate with the highest pooled rate; more than one means the corpus does not separate them. */
    best_by_recapture: best,
    sites,
};
const text = `${JSON.stringify(report, null, 2)}\n`;
if (out) writeFileSync(out, text);
else process.stdout.write(text);
