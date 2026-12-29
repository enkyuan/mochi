// How legible is the source of a rebuilt project? Counted in its files; nothing runs.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import ts from "typescript";
import type { Share } from "./look";

export interface Legibility {
    /** HTML elements written in a named component instead of in a page file. */
    elements: Share;
    /** Classes that are Tailwind utilities with named values. */
    named: Share;
    /** The others: values in brackets, and classes that only a stylesheet of the project explains. */
    arbitrary: number;
    recipes: number;
    /** Headers, footers, navigations and components that are written again in another file. */
    repeated: { name: string; files: string[] }[];
    longest: { file: string; lines: number };
}

/** Two pieces of markup are the same when this share of what they say, or of their structure, is. */
const ALIKE = 0.8;
/** Under another name a component has to say this many things to be known by them. */
const ENOUGH = 3;
const LANDMARKS = ["header", "footer", "nav"];
const TELLING = ["href", "src", "alt", "aria-label", "title", "d"];

const filesBelow = (dir: string): string[] =>
    existsSync(dir)
        ? readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
              const path = join(dir, entry.name);
              return entry.isDirectory() ? filesBelow(path) : [path];
          })
        : [];

/** A class without its variants: `min-[768px]:p-6` is `p-6`. */
export function utilityOf(token: string) {
    let depth = 0;
    let start = 0;
    for (const [i, c] of [...token].entries()) {
        if (c === "[" || c === "(") depth++;
        else if (c === "]" || c === ")") depth--;
        else if (c === ":" && depth === 0) start = i + 1;
    }
    return token.slice(start);
}

function classesOf(css: string) {
    const names = new Set<string>();
    for (const [, name] of css.matchAll(/\.((?:\\.|[A-Za-z_-])(?:\\.|[\w-])*)/g))
        names.add(name.replaceAll("\\", ""));
    return names;
}

type Element = ts.JsxOpeningElement | ts.JsxSelfClosingElement;
const isElement = (node: ts.Node): node is Element =>
    ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node);
const tagOf = (element: Element) => element.tagName.getText();

const parse = (path: string, text: string) =>
    ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);

/** A node and everything below it. */
function* nodesIn(node: ts.Node): Generator<ts.Node> {
    yield node;
    for (const child of node.getChildren()) yield* nodesIn(child);
}

const isWritten = (node: ts.Node): node is ts.LiteralLikeNode =>
    ts.isStringLiteral(node) ||
    ts.isNoSubstitutionTemplateLiteral(node) ||
    ts.isTemplateHead(node) ||
    ts.isTemplateMiddleOrTemplateTail(node);

/**
 * The words of every class attribute that is written out: `className`, `overlayClassName`, and in
 * the code of one, as in `` className={`p-4 ${className}`} ``. Also of a constant with such a name.
 */
function classesIn(source: ts.SourceFile) {
    return [...nodesIn(source)].flatMap((node) =>
        (ts.isJsxAttribute(node) || ts.isVariableDeclaration(node)) &&
        /className\d*$/i.test(node.name.getText()) &&
        node.initializer
            ? [...nodesIn(node.initializer)]
                  .filter(isWritten)
                  .flatMap((part) => part.text.split(/\s+/).filter(Boolean))
            : [],
    );
}

/** What a piece of markup says: its words, where its links and pictures lead, its components. */
function contentOf(root: ts.Node) {
    const said = new Set<string>();
    for (const node of nodesIn(root)) {
        if (ts.isJsxText(node) && node.text.trim()) said.add(node.text.replace(/\s+/g, " ").trim());
        if (isElement(node) && /^[A-Z]/.test(tagOf(node))) said.add(`<${tagOf(node)}>`);
        if (ts.isJsxAttribute(node) && node.initializer && ts.isStringLiteral(node.initializer))
            if (TELLING.includes(node.name.getText())) said.add(node.initializer.text);
    }
    return said;
}

/** How a component is built: every element with those around it and its props, and what it fills in. */
function structureOf(root: ts.Node) {
    const built = new Set<string>();
    const visit = (node: ts.Node, around: string) => {
        let inside = around;
        if (ts.isJsxElement(node) || ts.isJsxSelfClosingElement(node)) {
            const element = ts.isJsxElement(node) ? node.openingElement : node;
            const props = element.attributes.properties.map((prop) => prop.name?.getText() ?? "…");
            inside = `${around}<${tagOf(element)}`;
            built.add(`${inside} ${props.sort().join(" ")}`);
        }
        if (ts.isJsxExpression(node) && !ts.isJsxAttribute(node.parent)) built.add(around + node.getText());
        node.forEachChild((child) => visit(child, inside));
    };
    visit(root, "");
    return built;
}

interface Piece {
    name: string;
    file: string;
    content: Set<string>;
    /** Of a component. It is all there is when the words come through props. */
    structure?: Set<string>;
}

/** What a reader expects to find once: a component, or a landmark written out in a page. */
function piecesOf(source: ts.SourceFile, component: boolean): Piece[] {
    const file = source.fileName;
    if (component) {
        const name = file.split("/").at(-1)!;
        return [{ name, file, content: contentOf(source), structure: structureOf(source) }];
    }
    return [...nodesIn(source)].flatMap((node) => {
        const tag = ts.isJsxElement(node) ? tagOf(node.openingElement) : "";
        return LANDMARKS.includes(tag) ? [{ name: `<${tag}>`, file, content: contentOf(node) }] : [];
    });
}

function alike(a = new Set<string>(), b = new Set<string>()) {
    const shared = [...a].filter((part) => b.has(part)).length;
    return a.size > 0 && shared / Math.max(a.size, b.size) >= ALIKE;
}

/** Would a person have written the two once? */
function same(a: Piece, b: Piece) {
    if (a.name === b.name) return alike(a.content, b.content) || alike(a.structure, b.structure);
    const words = [...a.content].filter((said) => !said.startsWith("<"));
    return !!a.structure && !!b.structure && words.length >= ENOUGH && alike(a.content, b.content);
}

/** Pieces that are the same, by the files that hold them. */
function repeatedIn(pieces: Piece[]) {
    const groups: Piece[][] = [];
    for (const piece of pieces) {
        const group = groups.find(([first]) => same(first, piece));
        if (group) group.push(piece);
        else groups.push([piece]);
    }
    return groups
        .map((group) => ({ name: group[0].name, files: [...new Set(group.map((piece) => piece.file))] }))
        .filter((group) => group.files.length > 1);
}

export function measureLegibility(project: string): Legibility {
    const root = join(project, "src");
    const files = filesBelow(root).map((path) => ({
        path: relative(root, path).replaceAll("\\", "/"),
        text: readFileSync(path, "utf8"),
    }));
    const recipes = new Set(files.filter((f) => f.path.endsWith(".css")).flatMap((f) => [...classesOf(f.text)]));
    const measured: Legibility = {
        elements: { same: 0, of: 0 },
        named: { same: 0, of: 0 },
        arbitrary: 0,
        recipes: 0,
        repeated: [],
        longest: { file: "", lines: 0 },
    };
    const pieces: Piece[] = [];
    for (const { path, text } of files.filter((f) => f.path.endsWith(".tsx"))) {
        const source = parse(path, text);
        const component = path.startsWith("components/") && !path.startsWith("components/ui/");
        const lines = text.trimEnd().split("\n").length;
        if (lines > measured.longest.lines) measured.longest = { file: path, lines };
        if (component || path.startsWith("pages/")) {
            const elements = [...nodesIn(source)].filter((n) => isElement(n) && /^[a-z]/.test(tagOf(n)));
            measured.elements.of += elements.length;
            if (component) measured.elements.same += elements.length;
            pieces.push(...piecesOf(source, component));
        }
        for (const token of classesIn(source)) {
            measured.named.of++;
            if (recipes.has(token)) measured.recipes++;
            else if (utilityOf(token).includes("[")) measured.arbitrary++;
            else measured.named.same++;
        }
    }
    measured.repeated = repeatedIn(pieces);
    return measured;
}
