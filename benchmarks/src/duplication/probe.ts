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

export interface Probe {
    texts(everywhere: boolean): ShownText[];
    controls(): Control[];
    find(key: string, nth: number): Element | null;
    state(element: Element): string;
}

declare global {
    var duplicationProbe: Probe;
}

export function installProbe() {
    const CONTROLS =
        "button, summary, [role=button], [role=tab], [role=switch], [role=radio], [role=menuitem]," +
        "[aria-expanded], [aria-haspopup], input[type=radio], input[type=checkbox]";
    const STATES = ["aria-expanded", "aria-selected", "aria-pressed", "aria-checked"];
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
    /** The part of an element that is neither hidden nor cut off by the boxes around it. */
    function visibleBox(element: Element) {
        const own = getComputedStyle(element);
        const rect = element.getBoundingClientRect();
        if (own.visibility !== "visible" || own.display === "none" || Number(own.opacity) < 0.01)
            return null;
        let { left, top, right, bottom } = rect;
        let position = own.position;
        for (let box = parentOf(element); box; box = parentOf(box)) {
            const style = getComputedStyle(box);
            if (style.display === "none" || Number(style.opacity) < 0.01) return null;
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
        return right - left > 1 && bottom - top > 1 ? { left, top, right, bottom } : null;
    }
    /** What a control is called: by itself, by its label, or by its words. */
    const nameOf = (element: Element, words: (of: Element) => string | null) => {
        const label = (element as HTMLInputElement).labels?.[0];
        return element.getAttribute("aria-label") || words(element) || (label && words(label)) || "";
    };
    const keyOf = (element: Element) =>
        nameOf(element, (of) => of.textContent)
            .replace(/\s+/g, "")
            .toLowerCase()
            .slice(0, 80);
    const visibleControls = () =>
        everyElement().filter((element) => element.matches(CONTROLS) && visibleBox(element));

    globalThis.duplicationProbe = {
        texts(everywhere) {
            const shown: ShownText[] = [];
            for (const element of everyElement()) {
                if (UNSEEN.has(element.localName)) continue;
                const nodes = [...element.childNodes].filter((n) => n.nodeType === Node.TEXT_NODE);
                const text = squeeze(nodes.map((n) => n.nodeValue).join(" "));
                const box = text && visibleBox(element);
                if (!box) continue;
                const inView =
                    box.bottom > 0 &&
                    box.right > 0 &&
                    box.top < innerHeight &&
                    box.left < innerWidth;
                if (!everywhere && !inView) continue;
                const { x, y } = element.getBoundingClientRect();
                shown.push({ text, x: Math.round(x), y: Math.round(y) });
            }
            return shown;
        },
        controls() {
            const seen = new Map<string, number>();
            return visibleControls().map((element) => {
                const key = keyOf(element);
                const nth = seen.get(key) ?? 0;
                seen.set(key, nth + 1);
                const name = nameOf(element, (of) => (of as HTMLElement).innerText ?? of.textContent);
                return {
                    key,
                    nth,
                    label: squeeze(name).slice(0, 60) || "(no name)",
                    role: element.getAttribute("role") || element.localName,
                };
            });
        },
        find: (key, nth) => visibleControls().filter((e) => keyOf(e) === key)[nth] ?? null,
        state: (element) =>
            STATES.map((name) => element.getAttribute(name))
                .concat(String((element as HTMLInputElement).checked))
                .join("|"),
    };
}
