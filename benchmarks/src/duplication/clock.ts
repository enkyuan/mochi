// Lets the time of a page go by frames, whatever each of them takes: a busy computer makes the page
// slow, not jumpy. So two pages can be stopped at the same frame, where what a script moves has come
// as far on both. What the browser itself moves, and timers, go by the real time.

/** How a page was scrolled. Frames count from when that began. */
export interface Way {
    /** Where the page was, at each frame where that changed. */
    path: [frame: number, y: number][];
    /** The turns of the wheel. */
    wheel: [frame: number, by: number][];
}

export interface FrameClock {
    /** How many frames there were. */
    frame(): number;
    /** Lets the time go on until frame `at`, or stops it at once, and says at which frame it stands. */
    hold(at?: number): Promise<number>;
    goOn(): void;
    /** Writes down how the page is scrolled from now on, until `traced` asks for it. */
    trace(): void;
    traced(): Way;
    /** Takes the page along the same path as another one. A wheel then turns only what is in it. */
    follow(path: Way["path"]): void;
}

/** Runs in the page before its own scripts. */
export function installClock() {
    const FRAME = 1000 / 60;
    // A script that waits for the time to pass without giving back the page would wait for ever.
    const PATIENCE = 100_000;
    const now = performance.now.bind(performance);
    const nextFrame = requestAnimationFrame.bind(window);
    const RealDate = Date;
    const began = RealDate.now() - now();
    let [time, shown, since] = [now(), now(), now()];
    let [frames, asked, ids] = [0, 0, 0];
    let isHeld = false;
    let waiting = new Map<number, FrameRequestCallback>();
    let running = waiting;
    let way: Way | null = null;
    let tracedFrom = 0;
    let ahead: Way["path"] = [];
    let follows = false;
    let holds: { at: number; done: (frame: number) => void }[] = [];

    const clock = () => {
        const passed = now() - since;
        const least = isHeld ? 0 : ++asked > PATIENCE ? passed : Math.min(FRAME - 1, passed);
        return (shown = Math.max(shown, time + least));
    };
    /** Scrolls to where the page is to be at the next frame, whose callbacks then find it there. */
    const goAhead = () => {
        let to: number | null = null;
        while (ahead.length && ahead[0][0] <= frames + 1) to = ahead.shift()![1];
        if (to !== null) window.scrollTo({ top: to, behavior: "instant" });
    };
    const tick = () => {
        nextFrame(tick);
        if (isHeld) return;
        frames++;
        [time, since, asked] = [Math.max(time + FRAME, shown), now(), 0];
        const due = waiting;
        waiting = new Map();
        running = due;
        for (const [id, callback] of due) {
            // One of them can call off another.
            if (!due.delete(id)) continue;
            try {
                callback(time);
            } catch (error) {
                reportError(error);
            }
        }
        goAhead();
        if (way && way.path.at(-1)?.[1] !== scrollY) way.path.push([frames - tracedFrom, scrollY]);
        const reached = holds.filter(({ at }) => at <= frames);
        holds = holds.filter(({ at }) => at > frames);
        if (reached.length) isHeld = true;
        for (const { done } of reached) done(frames);
    };
    performance.now = clock;
    window.requestAnimationFrame = (callback) => {
        waiting.set(++ids, callback);
        return ids;
    };
    window.cancelAnimationFrame = (id) => {
        waiting.delete(id);
        running.delete(id);
    };
    const date = () => Math.floor(began + clock());
    globalThis.Date = new Proxy(RealDate, {
        construct: (_, args, made) => Reflect.construct(RealDate, args.length ? args : [date()], made),
        apply: () => new RealDate(date()).toString(),
        get: (_, name) => (name === "now" ? date : Reflect.get(RealDate, name)),
    });
    const own: FrameClock = {
        frame: () => frames,
        hold(at = frames) {
            isHeld = at <= frames;
            if (isHeld) return Promise.resolve(frames);
            return new Promise((done) => holds.push({ at, done }));
        },
        goOn() {
            isHeld = false;
        },
        trace() {
            [way, tracedFrom] = [{ path: [], wheel: [] }, frames];
        },
        traced() {
            const traced = way ?? { path: [], wheel: [] };
            way = null;
            return traced;
        },
        follow(path) {
            follows = true;
            ahead = path.map(([frame, y]) => [frames + frame, y]);
            goAhead();
        },
    };
    Object.defineProperty(globalThis, "mochiClock", { value: own });
    const turned = (event: WheelEvent) => {
        way?.wheel.push([frames - tracedFrom, event.deltaY]);
        if (!follows) return;
        // A list beside the page, for one, scrolls first if the pointer is on it.
        const scrolls = (part?: EventTarget) => {
            if (!(part instanceof Element) || part === document.documentElement || part === document.body) return false;
            const room = event.deltaY < 0 ? part.scrollTop : part.scrollHeight - part.clientHeight - part.scrollTop;
            return room >= 1 && /auto|scroll/.test(getComputedStyle(part).overflowY);
        };
        if (!event.composedPath().some(scrolls)) event.preventDefault();
    };
    addEventListener("wheel", turned, { capture: true, passive: false });
    nextFrame(tick);
}
