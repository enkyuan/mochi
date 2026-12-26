// Runs inside the compared pages: what a visitor sees, and which controls there are.
// `installProbe` is sent to the browser as text, so it can use nothing from this file but itself.

/** A text a visitor sees, and where its element starts in the viewport. */
export interface ShownText {
    text: string;
    x: number;
    y: number;
}

/** A control, found again on the other site by its words and its place among those with the same words. */
export interface Control {
    key: string;
    nth: number;
    label: string;
    role: string;
}

/** A link a visitor sees, and its full address. */
export interface ShownLink {
    key: string;
    label: string;
    href: string;
}

/** What a control says about itself: whether it is expanded, selected, pressed or checked. */
export type States = Record<string, string>;

export interface Probe {
    texts(everywhere: boolean): ShownText[];
    links(): ShownLink[];
    controls(): Control[];
    find(key: string, nth: number): Element | null;
    states(element: Element): States;
}

declare global {
    var duplicationProbe: Probe;
}

export function installProbe() {
    const CONTROLS =
        "button, summary, [role=button], [role=tab], [role=switch], [role=radio], [role=menuitem]," +
        "[aria-expanded], [aria-haspopup], input[type=radio], input[type=checkbox]";
    const STATES = ["expanded", "selected", "pressed", "checked"];
    const UNSEEN = new Set(["script", "style", "noscript", "template", "head", "title"]);
    const squeeze = (text: string) => text.replace(/\s+/g, " ").trim();

    function everyElement() {
        const found: Element[] = [];
        const roots: (Document | ShadowRoot)[] = [document];
        for (let root = roots.pop(); root; root = roots.pop())
            for (const element of root.querySelectorAll("*")) {
                found.push(element);
                if (element.shadowRoot) roots.push(element.shadowRoot);
            }
        return found;
    }
    function parentOf(element: Element): Element | null {
        const root = element.getRootNode();
        return (
            element.assignedSlot ??
            element.parentElement ??
            (root instanceof ShadowRoot ? root.host : null)
        );
    }
    /**
     * The part of an element that is neither hidden nor cut off by the boxes around it, and that
     * a visitor gets to by scrolling down: not a menu that waits beside the page.
     */
    function visibleBox(element: Element) {
        const own = getComputedStyle(element);
        const rect = element.getBoundingClientRect();
        // The browser knows what a closed `<details>` and `content-visibility` hide.
        if (own.visibility !== "visible" || Number(own.opacity) < 0.01 || !element.checkVisibility())
            return null;
        let { left, top, right, bottom } = rect;
        let position = own.position;
        for (let box = parentOf(element); box; box = parentOf(box)) {
            const style = getComputedStyle(box);
            if (Number(style.opacity) < 0.01) return null;
            // The page's own overflow scrolls, it does not cut off.
            if (box === document.body || box === document.documentElement) continue;
            // A box placed by another one leaves everything between the two.
            const holds =
                style.transform !== "none" ||
                (position === "absolute" ? style.position !== "static" : position !== "fixed");
            if (!holds) continue;
            const edge = box.getBoundingClientRect();
            if (style.overflowX !== "visible") {
                left = Math.max(left, edge.left);
                right = Math.min(right, edge.right);
            }
            if (style.overflowY !== "visible") {
                top = Math.max(top, edge.top);
                bottom = Math.min(bottom, edge.bottom);
            }
            position = style.position;
        }
        const beside = right <= 0 || left >= innerWidth;
        const beyond = position === "fixed" ? bottom <= 0 || top >= innerHeight : bottom + scrollY <= 0;
        if (beside || beyond || right - left <= 1 || bottom - top <= 1) return null;
        return { left, top, right, bottom };
    }
    /** The text that stands in an element itself. What a script wrote in pieces is one text. */
    function ownText(element: Element) {
        const closed = element instanceof HTMLDetailsElement && !element.open;
        if (closed || getComputedStyle(element).contentVisibility === "hidden") return "";
        const parts = [...element.childNodes].map((node) => {
            if (node.nodeType === Node.TEXT_NODE) return node.nodeValue;
            return node.nodeType === Node.ELEMENT_NODE ? " " : "";
        });
        return squeeze(parts.join(""));
    }
    /** What a control or a link is called: by itself, by its words, its label or its picture. */
    const nameOf = (element: Element, words: (of: Element) => string | null) => {
        const label = (element as HTMLInputElement).labels?.[0];
        return (
            element.getAttribute("aria-label") ||
            squeeze(words(element) ?? "") ||
            (label && words(label)) ||
            element.querySelector("img[alt]:not([alt=''])")?.getAttribute("alt") ||
            ""
        );
    };
    const keyOf = (element: Element) =>
        nameOf(element, (of) => of.textContent)
            .replace(/\s+/g, "")
            .toLowerCase()
            .slice(0, 80);
    const labelOf = (element: Element) =>
        squeeze(nameOf(element, (of) => (of as HTMLElement).innerText ?? of.textContent)).slice(0, 60) ||
        "(no name)";
    const visible = (selector: string) =>
        everyElement().filter((element) => element.matches(selector) && visibleBox(element));

    globalThis.duplicationProbe = {
        texts(everywhere) {
            const shown: ShownText[] = [];
            for (const element of everyElement()) {
                if (UNSEEN.has(element.localName)) continue;
                const text = ownText(element);
                const box = text && visibleBox(element);
                if (!box) continue;
                if (!everywhere && (box.bottom <= 0 || box.top >= innerHeight)) continue;
                const { x, y } = element.getBoundingClientRect();
                shown.push({ text, x: Math.round(x), y: Math.round(y) });
            }
            return shown;
        },
        links: () =>
            visible("a[href]:not([href^='javascript:' i])").map((element) => {
                const written = element.getAttribute("href")!;
                const href = URL.parse(written, document.baseURI)?.href ?? written;
                return { key: keyOf(element), label: labelOf(element), href };
            }),
        controls() {
            const seen = new Map<string, number>();
            return visible(CONTROLS).map((element) => {
                const key = keyOf(element);
                const nth = seen.get(key) ?? 0;
                seen.set(key, nth + 1);
                const role = element.getAttribute("role") || element.localName;
                return { key, nth, label: labelOf(element), role };
            });
        },
        find: (key, nth) => visible(CONTROLS).filter((element) => keyOf(element) === key)[nth] ?? null,
        states(element) {
            const states: States = {};
            for (const name of STATES) states[name] = element.getAttribute(`aria-${name}`) ?? "false";
            // A switch can be a checkbox on one site and a button on the other. A checkbox knows best.
            if (element instanceof HTMLInputElement) states.checked = String(element.checked);
            return states;
        },
    };
}
