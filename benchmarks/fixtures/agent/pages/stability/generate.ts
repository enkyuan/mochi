// Rebuilds the node-id stability fixtures (agent-schema/test/node-id.test.ts) from the synthetic
// pages below, so roles and names are what aria.rs computes and not hand-written:
//
//   bun benchmarks/fixtures/agent/pages/stability/generate.ts --mochi <mochi binary> [--check]
//
// The mochi binary must have `semantic --page-model` (feat/page-model or later). Each page becomes
// one capture-evidence file in a throwaway capture (every element 200x20 at the origin, no
// styles), `mochi semantic <capture> --page-model` turns them into page models, and those are
// written next to this script. Rust writes attributes sorted, so for `shifted` this script then
// reverses every element's attribute keys. --check compares instead of writing and exits 1 on a
// difference. Every element carries `data-fixture=<key>`, which no candidate reads, so tests can
// pair a node across variants.
//
// --check was last run against mochi built at feat/page-model 6775eae. This file is outside the
// agent-schema tsconfig; type-check it with `tsc --noEmit --strict` when changing it.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

type Child = El | string;
type El = { tag: string; attrs: Record<string, string>; children: Child[] };
const h = (tag: string, attrs: Record<string, string> = {}, ...children: Child[]): El => ({ tag, attrs, children });
const fx = (key: string, attrs: Record<string, string> = {}) => ({ ...attrs, "data-fixture": key });

const ROUTE = "https://shop.example.test/";
const TITLE = "Fixture shop";

/** The shop page and its variants: `layout` wraps main's content in a role-less div. */
function shop(o: { pricing?: string; subtree?: boolean; utilNav?: boolean; layout?: boolean } = {}): El {
    const li = (key: string, href: string, text: string) => h("li", fx(`nav-li-${key}`), h("a", fx(`nav-${key}`, { href }), text));
    const card = (key: string, title: string, body: string) =>
        h(
            "article",
            fx(`card-${key}`, { class: "card" }),
            h("h2", fx(`card-${key}-title`), title),
            h("p", fx(`card-${key}-body`), body),
            h("a", fx(`card-${key}-more`, { class: "more", href: `/p/${key}` }), "Learn more"),
            h("button", fx(`card-${key}-add`, { class: "add", type: "button" }), "Add to cart"),
        );
    const subtree = h(
        "section",
        fx("new", { class: "new" }),
        h("h2", fx("new-title"), "New this week"),
        h("p", fx("new-body"), "Fresh arrivals from the workshop."),
        h(
            "ul",
            fx("new-list"),
            h("li", fx("new-li-candles"), h("a", fx("new-candles", { href: "/c/candles" }), "Candles")),
            h("li", fx("new-li-bowls"), h("a", fx("new-bowls", { href: "/c/bowls" }), "Bowls")),
        ),
        h("a", fx("new-browse", { href: "/new" }), "Browse new arrivals"),
    );
    const utilNav = h(
        "nav",
        fx("util-nav"),
        h(
            "ul",
            fx("util-list"),
            h("li", fx("util-li-help"), h("a", fx("util-help", { href: "/help" }), "Help")),
            h("li", fx("util-li-account"), h("a", fx("util-account", { href: "/account" }), "Account")),
        ),
    );
    const mainContent: Child[] = [
        h("h1", fx("title"), "Spring catalog"),
        h("p", fx("intro"), "Hand-picked goods for the season."),
        ...(o.subtree ? [subtree] : []),
        h(
            "section",
            fx("featured", { "aria-label": "Featured" }),
            card("apron", "Linen apron", "Washed linen, two pockets."),
            card("tray", "Oak tray", "Oiled oak, carved by hand."),
        ),
        h(
            "form",
            fx("newsletter", { action: "/subscribe", "aria-label": "Newsletter", method: "post" }),
            h("label", fx("email-label", { for: "email" }), "Email"),
            h("input", fx("email", { autocomplete: "email", id: "email", name: "email", type: "email" })),
            h("button", fx("subscribe", { type: "submit" }), "Subscribe"),
        ),
    ];
    return h(
        "html",
        { lang: "en" },
        h(
            "body",
            { class: "page" },
            h(
                "header",
                fx("header", { class: "top" }),
                h("a", fx("home", { "aria-label": "Fixture shop home", href: "/" }), h("img", fx("logo", { alt: "", src: "/logo.svg" }))),
                ...(o.utilNav ? [utilNav] : []),
                h(
                    "nav",
                    fx("nav"),
                    h("ul", fx("nav-list"), li("shop", "/shop", "Shop"), li("pricing", "/pricing", o.pricing ?? "Pricing"), li("about", "/about", "About")),
                ),
            ),
            h("main", fx("main"), ...(o.layout ? [h("div", { class: "layout" }, ...mainContent)] : mainContent)),
            h(
                "footer",
                fx("footer"),
                h("nav", fx("footer-nav"), h("a", fx("terms", { href: "/terms" }), "Terms"), h("a", fx("privacy", { href: "/privacy" }), "Privacy")),
                h("p", fx("copyright"), "Fixture shop, a synthetic page."),
            ),
        ),
    );
}

/**
 * Content names that nest: a heading wrapping a link, a link wrapping a heading, icon buttons
 * named by their image's alt, and a listitem holding a link or plain text.
 */
function names(o: { story?: string; market?: string; search?: boolean } = {}): El {
    const icon = (key: string, alt: string) =>
        h("button", fx(key, { type: "button" }), h("img", fx(`${key}-icon`, { alt, src: `/i/${key}.svg` })));
    return h(
        "html",
        { lang: "en" },
        h(
            "body",
            { class: "page" },
            h(
                "main",
                fx("main"),
                h("h2", fx("story-title"), h("a", fx("story-link", { href: "/stories/field-notes" }), o.story ?? "Field notes")),
                h("a", fx("card-link", { href: "/stories/winter-market" }), h("h3", fx("card-title"), o.market ?? "Winter market")),
                h("div", { class: "toolbar" }, ...(o.search ? [icon("search", "Search")] : []), icon("close", "Close"), icon("menu", "Menu")),
                h(
                    "ul",
                    fx("list"),
                    h("li", fx("li-aprons"), h("a", fx("aprons", { href: "/c/aprons" }), "Aprons")),
                    h("li", fx("li-trays"), "Trays"),
                ),
            ),
        ),
    );
}

const PAGES: Record<string, { page: El; indent?: boolean; reverseAttrs?: boolean }> = {
    base: { page: shop() },
    shifted: { page: shop({ layout: true }), indent: true, reverseAttrs: true },
    rename: { page: shop({ pricing: "Plans" }) },
    "insert-subtree": { page: shop({ subtree: true }) },
    "insert-landmark": { page: shop({ utilNav: true }) },
    names: { page: names() },
    "names-rename": { page: names({ story: "Field journal", market: "Spring market" }) },
    "names-insert": { page: names({ search: true }) },
};

const XHTML = "http://www.w3.org/1999/xhtml";
const BOUNDS = { x: 0, y: 0, width: 200, height: 20 };

/** Capture evidence (src/evidence.rs `Capture`, schema 1) for one page, nodes in document order. */
function evidence(page: El, indent: boolean) {
    const nodes: unknown[] = [];
    const text = (parent: number, value: string) => nodes.push({ parent, kind: "text", value });
    const walk = (el: El, parent: number | null, depth: number) => {
        const id = nodes.length;
        nodes.push({
            parent,
            kind: "element",
            tag: el.tag,
            namespace: XHTML,
            attributes: Object.entries(el.attrs).map(([name, value]) => ({ name, namespace: null, value })),
            style: 0,
            pseudo: {},
            control: null,
            bounds: BOUNDS,
        });
        // Pretty-printed source: indentation text nodes around element children only.
        const pretty = indent && el.children.some((c) => typeof c !== "string");
        for (const c of el.children) {
            if (pretty) text(id, `\n${"  ".repeat(depth + 1)}`);
            if (typeof c === "string") text(id, c);
            else walk(c, id, depth + 1);
        }
        if (pretty) text(id, `\n${"  ".repeat(depth)}`);
    };
    walk(page, null, 0);
    return {
        schema_version: 1,
        url: ROUTE,
        metadata: { title: TITLE, base_url: ROUTE, lang: "en", doctype: "html", canonical: null, meta: [] },
        viewport: { width: 1440, height: 900 },
        color_scheme: "light",
        state: "initial",
        scope: "light-dom-cssom-before-after",
        nodes,
        styles: [{}],
        stylesheets: [],
        fonts: [],
        resources: [],
        screenshot: null,
        complete: true,
        issues: [],
    };
}

const args = process.argv.slice(2);
const mochi = args[args.indexOf("--mochi") + 1];
const check = args.includes("--check");
if (!args.includes("--mochi") || !mochi) {
    console.error("usage: generate.ts --mochi <mochi binary> [--check]");
    process.exit(2);
}

const here = dirname(fileURLToPath(import.meta.url));
const work = mkdtempSync(join(tmpdir(), "node-id-fixtures-"));
try {
    const capture = join(work, "capture");
    mkdirSync(join(capture, "reconstruction", "pages"), { recursive: true });
    const manifest = { pages: [] as unknown[] };
    for (const [name, { page, indent }] of Object.entries(PAGES)) {
        const file = `reconstruction/pages/${name}-1440x900.json`;
        writeFileSync(join(capture, file), JSON.stringify(evidence(page, indent ?? false)));
        manifest.pages.push({ url: ROUTE, final_url: ROUTE, status: 200, title: TITLE, source_evidence: [file] });
    }
    writeFileSync(join(capture, "manifest.json"), JSON.stringify(manifest));
    execFileSync(mochi, ["semantic", capture, "--page-model", "-o", join(work, "out")], { stdio: ["ignore", "ignore", "inherit"] });

    let differ = 0;
    for (const [name, { reverseAttrs }] of Object.entries(PAGES)) {
        let bytes = readFileSync(join(work, "out", "pages", `${name}-1440x900.json`), "utf8");
        if (reverseAttrs) {
            const model = JSON.parse(bytes);
            for (const n of model.nodes) if (n.kind === "element") n.attrs = Object.fromEntries(Object.entries(n.attrs).reverse());
            bytes = JSON.stringify(model, null, 2);
        }
        bytes += "\n";
        const target = join(here, `${name}.page-model.json`);
        if (!check) writeFileSync(target, bytes);
        else if (readFileSync(target, "utf8") !== bytes) {
            console.error(`${name}.page-model.json differs from what mochi writes`);
            differ++;
        }
    }
    console.log(check ? `${Object.keys(PAGES).length - differ} of ${Object.keys(PAGES).length} fixtures up to date` : `wrote ${Object.keys(PAGES).length} fixtures`);
    if (differ) process.exitCode = 1;
} finally {
    rmSync(work, { recursive: true, force: true });
}
